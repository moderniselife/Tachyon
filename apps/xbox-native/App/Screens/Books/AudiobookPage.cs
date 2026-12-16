using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.Core.PlayerUi;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Player.Controls;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.Media.Core;
using Windows.Media.Playback;
using Windows.System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.BookScreens
{
    /// <summary>
    /// Plays an audiobook (the audio hub's playBook in Android's AudioHub.kt): the cover, the title and chapter, and the player's own
    /// controls (the player's PlayerChrome: -10 / +10, previous and next chapter, the scrub bar over the whole book). A book of several
    /// files plays them one after the other. It carries on from where it was left, and saves its place every 15 seconds and when
    /// it is left. The parameter is the book id. (The title player cannot take it: that one opens titles, and a book is not one.)
    /// </summary>
    public sealed class AudiobookPage : Page
    {
        readonly Grid root = new Grid { Background = new SolidColorBrush(Windows.UI.Colors.Black) };
        readonly Grid cover = new Grid { Width = 420, Height = 630, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 0, 120) };
        readonly PlayerChrome chrome = new PlayerChrome { ShowSeekButtons = true, ShowScrubber = true };
        readonly Spinner spinner = new Spinner();
        readonly PlayerStatusView status = new PlayerStatusView();
        readonly DispatcherTimer tick = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(500) };
        readonly System.Diagnostics.Stopwatch clock = System.Diagnostics.Stopwatch.StartNew();

        BookDetail book;
        List<BookPart> parts;
        MediaPlayer player;
        MediaPlaybackList list;
        long pendingOffsetMs = -1;
        long lastSaveMs;
        bool gone;
        bool finished;

        public AudiobookPage()
        {
            NavigationCacheMode = NavigationCacheMode.Disabled;
            root.Children.Add(cover);
            root.Children.Add(spinner);
            root.Children.Add(chrome);
            root.Children.Add(status);
            Content = root;
            chrome.ShowPrevious = true;
            chrome.ShowNext = true;
            chrome.BackClicked += Leave;
            chrome.PlayPauseClicked += TogglePlay;
            chrome.SeekByClicked += d => SeekGlobal(Math.Max(0, Math.Min(Total, Position + d)));
            chrome.PreviousClicked += () => Chapter(-1);
            chrome.NextClicked += () => Chapter(1);
            chrome.Scrubber.SeekRequested += SeekGlobal;
            status.BackClicked += Leave;
            status.RetryClicked += () => { status.Hide(); _ = StartAsync(); };
            tick.Tick += (s, e) => OnTick();
            KeyDown += OnKeyDown;
        }

        long Total => book != null && book.DurationMs.HasValue ? book.DurationMs.Value : (parts == null ? 0 : parts.Sum(p => p.DurationMs));

        /// <summary>Where the listener is in the whole book.</summary>
        long Position
        {
            get
            {
                if (player == null || list == null || list.CurrentItem == null) return 0;
                var i = (int)list.CurrentItemIndex;
                return BookLogic.Global(parts, i, (long)player.PlaybackSession.Position.TotalMilliseconds);
            }
        }

        bool Playing => player != null && player.PlaybackSession.PlaybackState == MediaPlaybackState.Playing;

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            ShellPage.Current?.SetBarVisible(false);
            chrome.Heading = "";
            spinner.Visibility = Visibility.Visible;
            tick.Start();
            var _ = StartAsync(e.Parameter as string);
        }

        string bookId;

        Task StartAsync() => StartAsync(bookId);

        async Task StartAsync(string id)
        {
            bookId = id;
            try
            {
                book = await AppSession.Api.BookAsync(id);
                if (gone) return;
                parts = book == null ? new List<BookPart>() : BookLogic.Parts(book);
                if (parts.Count == 0) { status.Show("This audiobook has no audio to play yet."); spinner.Visibility = Visibility.Collapsed; return; }
                chrome.Heading = book.Title;
                chrome.Subheading = book.Author ?? "";
                var art = book.Art;
                cover.Children.Clear();
                cover.Children.Add(new ArtBox { ImageUrl = Tachyon.XboxNative.LibraryScreens.CardItem.Media(art?.Poster ?? art?.Thumb, 640), Bg = art?.Bg, Title = book.Title, TitleSize = 28, DecodeWidth = 640 });
                RoundedClip.Apply(cover, 18);
                Open(BookLogic.ResumeMs(book));
            }
            catch (Exception e)
            {
                if (gone) return;
                spinner.Visibility = Visibility.Collapsed;
                status.Show(Friendly.Message(e));
            }
        }

        void Open(long startMs)
        {
            CloseQuietly();
            var s = AppSession.Store.Current;
            list = new MediaPlaybackList { AutoRepeatEnabled = false };
            foreach (var p in parts)
            {
                // a part is on the person's own server: Urls.Media adds the token only there
                var uri = new Uri(Urls.Media(s.ServerUrl, p.Url, s.Token));
                list.Items.Add(new MediaPlaybackItem(MediaSource.CreateFromUri(uri)));
            }
            BookLogic.Locate(parts, startMs, out var index, out var offset);
            list.StartingItem = list.Items[index];
            pendingOffsetMs = offset;
            list.CurrentItemChanged += OnItemChanged;
            player = new MediaPlayer { AutoPlay = true, Source = list };
            player.MediaFailed += (p, a) => OnUi(() => { spinner.Visibility = Visibility.Collapsed; status.Show("This audiobook could not be played on this device."); });
            player.MediaOpened += (p, a) => OnUi(() => { spinner.Visibility = Visibility.Collapsed; ApplyPending(); });
            player.MediaEnded += (p, a) => OnUi(OnEnded);
            player.PlaybackSession.PlaybackStateChanged += (p, a) => OnUi(() => { chrome.SetPlaying(Playing); if (!Playing) Save(false); });
            lastSaveMs = clock.ElapsedMilliseconds;
            chrome.SetPlaying(true);
        }

        void OnItemChanged(MediaPlaybackList sender, CurrentMediaPlaybackItemChangedEventArgs args) => OnUi(ApplyPending);

        void ApplyPending()
        {
            if (player == null || pendingOffsetMs < 0) return;
            var at = pendingOffsetMs;
            pendingOffsetMs = -1;
            if (at > 0) player.PlaybackSession.Position = TimeSpan.FromMilliseconds(at);
        }

        void OnUi(Action a)
        {
            var _ = Dispatcher.RunAsync(Windows.UI.Core.CoreDispatcherPriority.Normal, () => { if (!gone) a(); });
        }

        // ---- the controls ----

        void TogglePlay()
        {
            if (player == null) return;
            if (Playing) player.Pause(); else player.Play();
        }

        void SeekGlobal(long ms)
        {
            if (player == null || list == null) return;
            BookLogic.Locate(parts, ms, out var index, out var offset);
            if (index == (int)list.CurrentItemIndex) player.PlaybackSession.Position = TimeSpan.FromMilliseconds(offset);
            else { pendingOffsetMs = offset; list.MoveTo((uint)index); }
        }

        void Chapter(int direction)
        {
            if (book == null || book.Chapters.Count == 0)
            {
                // no chapters: the parts are the chapters
                BookLogic.Locate(parts, Position, out var i, out var off);
                var to = direction < 0 && off > 3000 ? i : i + direction;
                if (to >= 0 && to < parts.Count) SeekGlobal(parts[to].StartMs);
                else if (direction < 0) SeekGlobal(0);
                return;
            }
            var chapters = book.Chapters.OrderBy(c => c.StartMs).ToList();
            var at = Position;
            var current = chapters.LastOrDefault(c => c.StartMs <= at) ?? chapters[0];
            var idx = chapters.IndexOf(current);
            if (direction < 0) SeekGlobal(at - current.StartMs > 3000 || idx == 0 ? current.StartMs : chapters[idx - 1].StartMs);
            else if (idx + 1 < chapters.Count) SeekGlobal(chapters[idx + 1].StartMs);
        }

        void OnKeyDown(object sender, KeyRoutedEventArgs e)
        {
            switch (e.Key)
            {
                case (VirtualKey)250:   // a remote's play key
                case (VirtualKey)179:   // the keyboard's play / pause key
                case VirtualKey.Pause:
                    TogglePlay(); e.Handled = true; break;
                case VirtualKey.GamepadRightShoulder: SeekGlobal(Math.Min(Total, Position + 30000)); e.Handled = true; break;
                case VirtualKey.GamepadLeftShoulder: SeekGlobal(Math.Max(0, Position - 10000)); e.Handled = true; break;
            }
        }

        // ---- time ----

        void OnTick()
        {
            if (gone || player == null || list == null || list.CurrentItem == null) return;
            var pos = Position;
            chrome.SetClock(pos, Total);
            var chapter = BookLogic.ChapterAt(book.Chapters, pos);
            chrome.Subheading = chapter != null && !string.IsNullOrEmpty(chapter.Title) ? chapter.Title : (book.Author ?? "");
            if (BookLogic.SaveDue(clock.ElapsedMilliseconds, lastSaveMs, Playing)) Save(false);
        }

        void OnEnded()
        {
            finished = true;
            chrome.SetPlaying(false);
            Save(true);
        }

        /// <summary>Saves the place (the finished book as 100 %). A failure is nobody's business: the next save tries again.</summary>
        void Save(bool done)
        {
            if (book == null || player == null) return;
            lastSaveMs = clock.ElapsedMilliseconds;
            var pos = done ? Total : Position;
            if (pos <= 0 && !done) return;
            var pct = done ? 1.0 : BookLogic.Percent(pos, Total);
            var id = book.Id;
            var api = AppSession.Api;
            var _ = Task.Run(async () => { try { await api.SaveBookProgressAsync(id, pos, pct, done ? (bool?)true : null); } catch (Exception) { } });
        }

        // ---- leaving ----

        void Leave()
        {
            if (!ShellPage.Current.GoBack()) ShellPage.Current.GoTop(RouteTable.Home);
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            if (!finished) Save(false);
            gone = true;
            tick.Stop();
            CloseQuietly();
        }

        void CloseQuietly()
        {
            var p = player;
            player = null;
            if (list != null) list.CurrentItemChanged -= OnItemChanged;
            list = null;
            if (p == null) return;
            try { p.Pause(); p.Source = null; p.Dispose(); } catch (Exception) { }
        }
    }
}
