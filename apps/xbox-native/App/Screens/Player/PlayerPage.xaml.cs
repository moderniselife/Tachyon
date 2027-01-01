// The player screen: the video, the controls (PlayerChrome), the skip button, the Up next card, the menus,
// the watch-together panel and the "server is restarting" screen, over the PlaybackEngine.
//
// Gamepad: A plays / pauses (or presses the button it is on), Left / Right seek 10 s while the controls are hidden,
// Up / Down show them, LB / RB seek -10 s / +30 s, Menu or View show them, B leaves (or closes a menu).
// Keyboard and mouse: Space, Enter, arrows, media keys, F for full screen, click shows or hides the controls,
// double-click a half to skip 10 s, drag on the scrub bar.
//
// Ported from apps/android .../ui/PlayerScreen.kt and Vms.kt (PlayerVm), apps/apple Shared/NextUpView.swift.
// UNVERIFIED locally: UWP builds only in CI.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.Core.Parties;
using Tachyon.Core.Playback;
using Tachyon.Core.PlayerUi;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Player.Controls;
using Tachyon.XboxNative.Player.Engine;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.System;
using Windows.UI.ViewManagement;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.Player
{
    public sealed partial class PlayerPage : Page
    {
        readonly System.Diagnostics.Stopwatch clock = System.Diagnostics.Stopwatch.StartNew();
        readonly ControlsState controls = new ControlsState();
        readonly DispatcherTimer tick = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(250) };
        readonly CancellationTokenSource life = new CancellationTokenSource();

        PlaybackEngine engine;
        Action onPlayerChanged;
        Action<string> onSubtitleText;
        ApiClient api;
        PlayerArgs args;
        bool gone;
        /// <summary>A live channel (Live TV): nothing to scrub, seek, resume or queue.</summary>
        bool IsLive { get { return args != null && !string.IsNullOrEmpty(args.ChannelId); } }
        /// <summary>A finished download from this device: no play session on the server.</summary>
        bool IsOffline { get { return args != null && !string.IsNullOrEmpty(args.OfflineJobId); } }
        long lastOfflineSaveMs;
        /// <summary>A YouTube video (or a trailer): the same player, its own stream.</summary>
        bool IsYouTube { get { return args != null && !string.IsNullOrEmpty(args.YouTubeId); } }
        /// <summary>An audiobook: the parts one after another, the cover instead of a picture.</summary>
        bool IsBook { get { return args != null && !string.IsNullOrEmpty(args.BookId); } }
        /// <summary>Not a title from the library (so no tracks, versions, subtitles, trickplay or watch party).</summary>
        bool IsExternal { get { return IsYouTube || IsBook; } }
        /// <summary>Nothing to scrub or seek: a live channel or a live YouTube stream.</summary>
        bool NoSeek { get { return IsLive || (engine != null && engine.LiveStream); } }
        BookDetail book;
        string lastSubheading;
        readonly Grid cover = new Grid { Width = 420, Height = 630, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 0, 120), Visibility = Visibility.Collapsed, IsHitTestVisible = false };

        // the layers over the video
        readonly Grid surface = new Grid { Background = new SolidColorBrush(Windows.UI.Colors.Transparent) };
        readonly SubtitleOverlay subtitles = new SubtitleOverlay();
        readonly Spinner spinner = new Spinner { Visibility = Visibility.Collapsed };
        // "Still starting…" under the spinner after 5 s, a stronger line after 20 s (SlowStartNotice): one clock per play attempt
        readonly TextBlock slowNotice = Kit.Text("", 26, "Ink2Brush");
        // "Step 2 of 3 · Fetching the first part" above the spinner while the server starts the stream (nothing from an older server)
        readonly TextBlock stepNotice = Kit.Text("", 26, "Ink2Brush");
        string stepLine, stepSession;
        bool stageDone, stageBusy;
        long lastStageMs = -10000;
        long waitingSinceMs = -1;
        bool startedPlaying, heavyFile;
        readonly PlayerChrome chrome = new PlayerChrome();
        readonly Button skipButton = Kit.Primary("Skip intro");
        readonly NextUpCard nextCard = new NextUpCard();
        readonly PlayerBanner toast = new PlayerBanner { VerticalAlignment = VerticalAlignment.Bottom, Margin = new Thickness(0, 0, 0, 380) };
        readonly StartNotes startNotes = new StartNotes();
        readonly PlayerBanner qualityBanner = new PlayerBanner { VerticalAlignment = VerticalAlignment.Bottom, Margin = new Thickness(0, 0, 0, 170) };
        readonly PlayerBanner noteBanner = new PlayerBanner { VerticalAlignment = VerticalAlignment.Bottom, Margin = new Thickness(0, 0, 0, 96) };
        // the dub's state line ("Dub starting, about 20 s"); under the restart banner, over the video
        readonly PlayerBanner dubBanner = new PlayerBanner { VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(0, 110, 0, 0) };
        readonly PlayerBanner restartBanner = new PlayerBanner { VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(0, 28, 0, 0) };
        // the update vote (Now, In 1 hour ...), in the same place as the restart banner
        readonly UpdateVoteBanner voteBanner = new UpdateVoteBanner { VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(0, 28, 0, 0) };
        UpdateNotice updateNotice;
        string myUpdateVote;
        readonly RestartingView restarting = new RestartingView();
        readonly PlayerStatusView status = new PlayerStatusView();

        // what the screen knows about what is playing
        string lastTitleId;
        PlayItem lastItem;
        PlayItem advancedFrom;
        long lastPos;
        bool ended, nextDismissed, advancing;
        // the sleep timer and "Are you still watching?" live as long as this screen does (they carry over from one episode to the next)
        readonly SleepTimer sleep;
        readonly StillWatching stillWatching = new StillWatching();
        readonly PlayerQuestionView askView = new PlayerQuestionView();
        readonly PlayerQuestionView haltView = new PlayerQuestionView();
        long askedAtMs, haltAtPos;
        bool haltEnded, asking, halting;
        string lastSleepLabel;
        bool Blocked { get { return status.Visibility == Visibility.Visible || restarting.Visibility == Visibility.Visible || askView.Visibility == Visibility.Visible || haltView.Visibility == Visibility.Visible; } }
        SkipKind skipDismissed = SkipKind.None; // Back dismissed this Skip button; it stays gone for that intro or credits
        bool promptHeld;                         // the Skip or Next episode prompt has the focus (and the rest of the UI is hidden)
        int countdown = -1;
        long endedAtMs;
        bool subtitleSearchOn;
        string preferredSubtitleLanguage;

        // watch together
        PartySession party;
        CancellationTokenSource partyCts;
        PartyPanel partyPanel;

        // restarts and stalls
        bool restartLoop;
        // after a restart: a new session at the same place ("Tachyon restarted, picking up where you left off")
        bool resumed;
        int resumeTries;
        bool resumeBusy;
        bool warnedOfRestart;
        long? restartAtUnix;
        long lastNoticePollMs, bufferingSinceMs;
        bool noticePolling, stallChecking;
        int stallReopens;

        Button lastChip;
        PlayerSheet findSheet;

        public PlayerPage()
        {
            RunMarker.BeginPlaying();   // before anything of the player is made: a crash from here on leaves its trail
            sleep = new SleepTimer(() => clock.ElapsedMilliseconds);
            InitializeComponent();
            NavigationCacheMode = NavigationCacheMode.Disabled;
            BuildLayers();
        }

        // =========================================================================================
        // layout
        // =========================================================================================

        void BuildLayers()
        {
            Root.Children.Add(cover);
            Root.Children.Add(surface);
            Root.Children.Add(subtitles);
            Root.Children.Add(spinner);
            slowNotice.HorizontalAlignment = HorizontalAlignment.Center;
            slowNotice.VerticalAlignment = VerticalAlignment.Center;
            slowNotice.Margin = new Thickness(0, 150, 0, 0);
            slowNotice.TextWrapping = TextWrapping.Wrap;
            slowNotice.TextAlignment = TextAlignment.Center;
            slowNotice.MaxWidth = 900;
            slowNotice.IsHitTestVisible = false;
            slowNotice.Visibility = Visibility.Collapsed;
            Root.Children.Add(slowNotice);
            stepNotice.HorizontalAlignment = HorizontalAlignment.Center;
            stepNotice.VerticalAlignment = VerticalAlignment.Center;
            stepNotice.Margin = new Thickness(0, 0, 0, 150);
            stepNotice.TextAlignment = TextAlignment.Center;
            stepNotice.MaxWidth = 900;
            stepNotice.IsHitTestVisible = false;
            stepNotice.Visibility = Visibility.Collapsed;
            Root.Children.Add(stepNotice);
            Root.Children.Add(chrome);
            skipButton.HorizontalAlignment = HorizontalAlignment.Right;
            skipButton.VerticalAlignment = VerticalAlignment.Bottom;
            skipButton.Visibility = Visibility.Collapsed;
            Root.Children.Add(skipButton);
            nextCard.HorizontalAlignment = HorizontalAlignment.Right;
            Root.Children.Add(nextCard);
            Root.Children.Add(toast);
            Root.Children.Add(noteBanner);
            Root.Children.Add(qualityBanner);
            Root.Children.Add(restartBanner);
            Root.Children.Add(voteBanner);
            voteBanner.ChoiceClicked += async id =>
            {
                var before = myUpdateVote;
                myUpdateVote = id;
                var r = await api.PlayerUpdateVoteAsync(id, life.Token);
                if (r == null) myUpdateVote = before;
                else { if (r.Update != null) updateNotice = r.Update; myUpdateVote = r.MyVote ?? id; }
            };
            Root.Children.Add(dubBanner);
            Root.Children.Add(restarting);
            Root.Children.Add(status);
            Root.Children.Add(askView);
            Root.Children.Add(haltView);
            askView.FirstClicked += () => { stillWatching.Interact(); HideAsk(); var _ = AdvanceAsync(); };
            askView.SecondClicked += Leave;
            haltView.FirstClicked += async () => { stillWatching.Interact(); await ResumeAfterHaltAsync(); };
            haltView.SecondClicked += Leave;
            Root.PointerPressed += (s, e) => stillWatching.Interact();
            LayoutFloaters();

            surface.Tapped += OnSurfaceTapped;
            surface.DoubleTapped += OnSurfaceDoubleTapped;
            Root.PointerMoved += OnPointerMoved;
            KeyDown += OnKeyDown;
            PreviewKeyDown += (s, e) =>
            {
                // remember whether this key found the controls hidden, and end a wind-back run on any key but Left/Right
                stillWatching.Interact();
                keyFoundControlsHidden = !controls.Visible;
                if (Horizontal(e.Key) == 0) seekRunAt = -1;
                Poke();
                // on a PC the Space bar plays and pauses whatever has the focus (a focused button would take it)
                if (engine != null && !PlayerSheet.IsOpen && !Blocked && PcInput.SpaceTogglesPlayback(e))
                { if (!e.KeyStatus.WasKeyDown) engine.TogglePlayPause(); e.Handled = true; }
            };

            chrome.BackClicked += Leave;
            chrome.PlayPauseClicked += () => { if (engine != null) engine.TogglePlayPause(); Poke(); };
            chrome.SeekByClicked += d => { if (engine != null) engine.SeekBy(d); Poke(); };
            chrome.PreviousClicked += async () => { if (IsBook) { if (engine != null) engine.StepChapter(-1); Poke(); } else if (engine != null) await engine.PreviousAsync(); };
            chrome.NextClicked += async () => { if (IsBook) { if (engine != null) engine.StepChapter(1); Poke(); } else await AdvanceAsync(); };
            chrome.Scrubber.SeekRequested += ms => { if (engine != null) engine.SeekTo(ms); Poke(); };

            // no Poke: the controls stay hidden, so the next A or Enter pauses again
            skipButton.Click += async (s, e) =>
            {
                if (engine == null) return;
                skipDismissed = engine.CurrentSkip.Kind;
                ApplyControls();
                await engine.PerformSkipAsync();
            };
            nextCard.PlayClicked += async () => await AdvanceAsync();
            nextCard.DismissClicked += () => { nextDismissed = true; countdown = -1; UpdateNextCard(); ApplyControls(); };
            restarting.LeaveClicked += Leave;
            status.BackClicked += Leave;
            status.OtherVersionClicked += async () => { status.Hide(); if (engine != null) await engine.TryAnotherVersionAsync(lastPos > 0 ? lastPos : args.StartMs); };
            status.RetryClicked += async () => { status.Hide(); await ReopenAsync(lastPos > 0 ? lastPos : args.StartMs); };

            tick.Tick += OnTick;
        }

        /// <summary>The skip button and the Up next card sit above the controls while those show.</summary>
        void LayoutFloaters()
        {
            var bottom = controls.Visible && !PlayerSheet.IsOpen ? 330.0 : 96.0;
            skipButton.Margin = new Thickness(0, 0, 96, bottom);
            nextCard.Margin = new Thickness(0, 0, 96, bottom);
            subtitles.SetLifted(controls.Visible && !PlayerSheet.IsOpen);
        }

        // =========================================================================================
        // coming and going
        // =========================================================================================

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            RunMarker.Step("player screen shown");
            base.OnNavigatedTo(e);
            open++;
            ShellPage.Current.BackHook = OnBackPressed;
            args = PlayerArgs.FromRouteParameter(e.Parameter);
            api = AppSession.Api;
            var settings = AppSession.Store.Current;
            api.PlaybackToken = settings.Token;
            api.PlaybackProfileId = settings.ProfileId ?? (settings.Profile == null ? null : settings.Profile.Id);

            // coming back from the mini player (Windows PC): the same engine, still playing, is handed back; nothing restarts
            var returning = MiniVideo.Adopt(args);
            engine = returning ?? new PlaybackEngine(api);
            onPlayerChanged = () => Video.SetMediaPlayer(engine == null ? null : engine.MediaPlayer);
            onSubtitleText = t => subtitles.SetText(t);
            engine.PlayerChanged += onPlayerChanged;
            engine.SessionOpened += OnSessionOpened;
            engine.DubChanged += OnDubChanged;
            engine.QualityChanged += OnQualityChanged;
            engine.StorageNote += OnStorageNote;
            engine.StateChanged += OnStateChanged;
            engine.PositionChanged += OnPositionChanged;
            engine.SkipChanged += OnSkipChanged;
            engine.SubtitleTextChanged += onSubtitleText;
            engine.Ended += OnEnded;
            engine.UserCommanded += OnUserCommanded;

            controls.Poke(clock.ElapsedMilliseconds);
            if (returning != null)
            {
                Video.SetMediaPlayer(engine.MediaPlayer);
                if (engine.Session != null) OnSessionOpened(engine.Session);
                OnStateChanged(engine.State);
                OnPositionChanged(engine.PositionMs, engine.DurationMs);
                ApplyControls();
                tick.Start();
                var _r = ResumeAfterMiniAsync();
                return;
            }
            ApplyControls();
            spinner.Visibility = Visibility.Visible;
            waitingSinceMs = clock.ElapsedMilliseconds;
            tick.Start();
            var _ = StartAsync();
        }

        /// <summary>The part of StartAsync that is not opening the video: whether Find subtitles is on offer.</summary>
        async Task ResumeAfterMiniAsync()
        {
            try
            {
                subtitleSearchOn = await api.SubtitleSearchEnabledAsync(life.Token);
                var prefs = await api.PreferencesAsync();
                if (prefs != null) preferredSubtitleLanguage = prefs.SubtitleLanguage;
                if (!gone) RefreshChips();
            }
            catch (Exception) { /* Find subtitles just stays hidden */ }
        }

        // ---- the mini player (Windows PC only) ----

        /// <summary>Offered on a PC for a film, an episode, YouTube or a channel: not for a download, a watch party or an audiobook (see MiniVideoLogic).</summary>
        bool CanMinimise { get { return !gone && engine != null && engine.Session != null && engine.State != PlayerState.Failed && MiniVideo.CanMinimise(IsOffline, party != null, IsBook); } }

        /// <summary>Hands the playing engine to the floating mini player and goes back to the page behind: the play carries on, nothing restarts.</summary>
        void Minimise()
        {
            if (!CanMinimise) return;
            var eng = engine;
            var title = lastItem == null ? null : PlayerHeading.Heading(lastItem);
            // let go of the engine (the page must not stop it as it leaves) and of the picture, then give it to the mini player
            engine = null;
            Detach(eng);
            Video.SetMediaPlayer(null);
            MiniVideo.Minimise(eng, args, title);
            Leave();
        }

        void Detach(PlaybackEngine eng)
        {
            eng.PlayerChanged -= onPlayerChanged;
            eng.SessionOpened -= OnSessionOpened;
            eng.StateChanged -= OnStateChanged;
            eng.PositionChanged -= OnPositionChanged;
            eng.SkipChanged -= OnSkipChanged;
            eng.SubtitleTextChanged -= onSubtitleText;
            eng.Ended -= OnEnded;
            eng.UserCommanded -= OnUserCommanded;
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            base.OnNavigatedFrom(e);
            gone = true;
            open--;
            if (ShellPage.Current != null) ShellPage.Current.BackHook = null;
            RunMarker.Step("leaving the player");
            tick.Stop();
            life.Cancel();
            SaveOfflinePlace(true);
            LeavePartyQuietly();
            var eng = engine;
            engine = null;
            Video.SetMediaPlayer(null);
            if (eng != null) { var _ = TearDownAsync(eng); }
            else if (open == 0) RunMarker.Running();   // handed to the mini player: the screen is gone, the app is just running
        }

        static int open;   // player screens alive: leaving one while the next opens must not wipe the next one's trail

        static async Task TearDownAsync(PlaybackEngine eng)
        {
            try { await eng.StopAsync(); } catch (Exception) { }
            eng.Dispose();
            if (open == 0) RunMarker.Running();
            // the server has the place now: Home (Continue watching) reads again; asking before it did got the old one
            try { PlaceSaved?.Invoke(); } catch (Exception) { }
        }

        /// <summary>Raised (off the UI thread) once a play session has been stopped and the server has where it ended.</summary>
        public static event Action PlaceSaved;

        async Task StartAsync()
        {
            try
            {
                if (IsOffline) { await StartOfflineAsync(); return; }
                if (IsLive)
                {
                    lastTitleId = args.ChannelId;
                    await engine.OpenChannelAsync(args.ChannelId);
                    return;
                }
                if (IsYouTube) { lastTitleId = args.YouTubeId; await engine.OpenYouTubeAsync(args.YouTubeId, null); return; }
                if (IsBook) { await StartBookAsync(null); return; }
                var opts = new OpenOptions { StartMs = args.StartMs, FileId = args.FileId, AudioIndex = args.AudioIndex, SubtitleIndex = args.SubtitleIndex };
                Party joined = null;
                if (!string.IsNullOrEmpty(args.PartyCode))
                {
                    joined = await api.GetPartyAsync(args.PartyCode);
                    if (joined != null)
                    {
                        if (string.IsNullOrEmpty(args.TitleId)) args.TitleId = joined.TitleId;
                        if (!opts.StartMs.HasValue) opts.StartMs = joined.PositionNowMs;
                    }
                }
                lastTitleId = args.TitleId;
                if (args.Queue != null) await engine.OpenQueueAsync(args.Queue, opts);
                else await engine.OpenAsync(args.TitleId, opts);
                if (gone) return;
                if (joined != null && engine.State != PlayerState.Failed) AttachParty(joined);
            }
            catch (Exception e)
            {
                if (!gone) status.Show(Say(e), (e as PlaybackApiException)?.Code);
            }
            try
            {
                subtitleSearchOn = await api.SubtitleSearchEnabledAsync(life.Token);
                var prefs = await api.PreferencesAsync();
                if (prefs != null) preferredSubtitleLanguage = prefs.SubtitleLanguage;
            }
            catch (Exception) { /* Find subtitles just stays hidden */ }
        }

        /// <summary>Opens the audiobook at where this profile left off (or at startMs), with its cover behind the controls.</summary>
        async Task StartBookAsync(long? startMs)
        {
            if (book == null) book = await api.BookAsync(args.BookId);
            if (gone) return;
            if (book == null) { status.Show("That audiobook can't be found."); return; }
            lastTitleId = book.Id;
            var art = book.Art;
            cover.Children.Clear();
            cover.Children.Add(new ArtBox { ImageUrl = Tachyon.XboxNative.LibraryScreens.CardItem.Media(art == null ? null : (art.Poster ?? art.Thumb), 640), Bg = art == null ? null : art.Bg, Title = book.Title, TitleSize = 28, DecodeWidth = 640 });
            RoundedClip.Apply(cover, 18);
            cover.Visibility = Visibility.Visible;
            await engine.OpenAudiobookAsync(book, startMs ?? args.StartMs ?? BookLogic.ResumeMs(book));
        }

        /// <summary>Plays a finished download from the device's folder, where the viewer left off.</summary>
        async Task StartOfflineAsync()
        {
            var store = DownloadScreens.OfflineHost.Controller.Store;
            var item = store.Get(args.OfflineJobId);
            if (item == null || store.FileOf(item) == null) { status.Show("This download is no longer on the device."); return; }
            lastTitleId = item.TitleId;
            var from = args.StartMs ?? (item.Played ? 0 : PlaybackLogic.ResumeAt(item.PositionMs, item.DurationMs));
            await engine.OpenOfflineAsync(item, store, from);
        }

        /// <summary>Remembers the place in a download (every few seconds, and for good when leaving, which also sends it to the server when there is a network).</summary>
        void SaveOfflinePlace(bool leaving)
        {
            if (!IsOffline || lastTitleId == null) return;
            var dur = engine != null && engine.DurationMs > 0 ? (long?)engine.DurationMs : (lastItem != null ? lastItem.DurationMs : null);
            var c = DownloadScreens.OfflineHost.Controller;
            if (leaving) { var _ = c.WatchedAsync(lastTitleId, lastPos, dur); }
            else c.Store.RecordProgress(lastTitleId, lastPos, DownloadLogic.Finished(lastPos, dur), DateTime.UtcNow);
        }

        void Leave()
        {
            if (gone) return;
            if (!ShellPage.Current.GoBack()) ShellPage.Current.GoTop(RouteTable.Home);
        }

        static string Say(Exception e)
        {
            if (e is PlaybackApiException || e is ApiException) return e.Message;
            return Friendly.Message(e);
        }

        // =========================================================================================
        // what the engine tells us
        // =========================================================================================

        /// <summary>The dub's line: kept on screen while it is being made, a few seconds for anything else.</summary>
        void OnDubChanged()
        {
            if (gone || engine == null) return;
            var line = engine.DubLine;
            if (string.IsNullOrEmpty(line)) dubBanner.Hide();
            else dubBanner.Show(line, engine.DubBusy ? 0 : 8000);
        }

        // "Playing in lower quality to keep it smooth": the server's sentence, over the picture while the quality is lowered
        // (the way back is the "Original quality" chip, or Quality > Back to original quality).
        void OnQualityChanged()
        {
            if (gone || engine == null) return;
            var line = engine.QualityLine;
            if (string.IsNullOrEmpty(line)) qualityBanner.Hide(); else qualityBanner.Show(line, 12000);
            RefreshChips();
        }

        void OnStorageNote(string note) { if (!gone) noteBanner.Show(note, 9000); }

        void OnSessionOpened(PlaySession s)
        {
            if (gone) return;
            var copy = s.Versions.FirstOrDefault(v => v.FileId == s.FileId);
            heavyFile = copy != null && SlowStartNotice.IsHeavy(copy.Resolution, copy.Hdr);
            lastTitleId = s.Title.Id;
            stepLine = null; stageDone = false; stepSession = s.Id; lastStageMs = -10000;
            nextDismissed = false;
            countdown = -1;
            ended = false;
            advancing = false;
            status.Hide();
            var skipped = advancedFrom == null ? null : EpisodeNotes.Between(advancedFrom, s.Title);
            advancedFrom = null;
            var note = startNotes.For(skipped, s.Note);
            if (note != null) noteBanner.Show(note, 7000);
            lastItem = s.Title;

            chrome.Heading = PlayerHeading.Heading(s.Title);
            lastSubheading = IsLive ? "Live" : (IsExternal ? PlayerSources.Subheading(s.Title, s.Chapters, engine.PositionMs) : PlayerHeading.Subheading(s.Title));
            chrome.Subheading = lastSubheading;
            chrome.ShowScrubber = !NoSeek;
            chrome.ShowSeekButtons = !NoSeek;
            chrome.ShowPrevious = args.Queue != null || IsBook;
            chrome.ShowNext = HasNextPage || IsBook;
            chrome.Scrubber.Chapters = s.Chapters;
            SetTrickplay(s.Trickplay);
            if (s.Trickplay == null && !IsLive && !IsOffline && !IsExternal) { var _ = LoadTrickplayAsync(s.Title.Id); }
            OnQualityChanged();
            UpdateNextCard();
            Poke();
        }

        void SetTrickplay(TrickplayManifest m)
        {
            chrome.Scrubber.Trickplay = m;
            chrome.Scrubber.SheetUrl = m == null ? (Func<int, string>)null :
                (i => MediaUrls.Absolute(TrickplayLogic.SheetUrl(m, i), api.BaseUrl, api.PlaybackToken));
        }

        async Task LoadTrickplayAsync(string titleId)
        {
            try
            {
                var m = await api.TrickplayAsync(titleId, life.Token);
                if (!gone && m != null && lastTitleId == titleId) SetTrickplay(m);
            }
            catch (Exception) { /* no thumbnails is fine */ }
        }

        void OnStateChanged(PlayerState st)
        {
            if (gone) return;
            chrome.SetPlaying(st == PlayerState.Playing);
            var waiting = st == PlayerState.Opening || st == PlayerState.Buffering;
            spinner.Visibility = waiting ? Visibility.Visible : Visibility.Collapsed;
            if (st == PlayerState.Opening && waitingSinceMs < 0) { startedPlaying = false; heavyFile = false; }
            if (st == PlayerState.Playing) { startedPlaying = true; resumed = false; resumeTries = 0; }
            if (!waiting) { waitingSinceMs = -1; slowNotice.Visibility = Visibility.Collapsed; }
            else if (waitingSinceMs < 0) waitingSinceMs = clock.ElapsedMilliseconds;
            if (st == PlayerState.Failed) { var _ = HandleFailureAsync(); }
            ApplyControls();
        }

        void OnPositionChanged(long pos, long dur)
        {
            if (gone) return;
            lastPos = pos;
            if (IsBook && engine != null && engine.Session != null)
            {
                // the line under the heading is the chapter that is playing
                var line = PlayerSources.Subheading(engine.Session.Title, engine.Session.Chapters, pos);
                if (line != lastSubheading) { lastSubheading = line; chrome.Subheading = line; }
            }
            if (IsOffline && clock.ElapsedMilliseconds - lastOfflineSaveMs > 5000) { lastOfflineSaveMs = clock.ElapsedMilliseconds; SaveOfflinePlace(false); }
            if (controls.Visible) chrome.SetClock(pos, dur);
        }

        void OnSkipChanged(SkipAction a)
        {
            if (gone) return;
            if (a.Kind != skipDismissed) skipDismissed = SkipKind.None;
            var show = (a.Kind == SkipKind.SkipIntro || a.Kind == SkipKind.SkipCredits) && a.Kind != skipDismissed;
            skipButton.Content = a.Kind == SkipKind.SkipCredits ? "Skip credits" : "Skip intro";
            skipButton.Visibility = show && !PlayerSheet.IsOpen ? Visibility.Visible : Visibility.Collapsed;
            ApplyControls();
        }

        void OnEnded()
        {
            if (gone) return;
            ended = true;
            endedAtMs = clock.ElapsedMilliseconds;
            if (sleep.StopsAtEnd) { var _h = HaltAsync(SleepChoices.Ended); return; }
            if (!HasNextPage || nextDismissed) { Leave(); return; }
            countdown = PlaybackLogic.CountdownSeconds;
            UpdateNextCard();
        }

        void OnUserCommanded(UserCommand c)
        {
            var p = party;
            if (p == null || gone) return;
            var playing = c.Kind == UserCommandKind.Play ? true : c.Kind == UserCommandKind.Pause ? false : (engine != null && !engine.IsPaused);
            var _ = p.LocalControlAsync(playing, c.PositionMs, c.Kind == UserCommandKind.OpenedTitle ? c.TitleId : null, CancellationToken.None);
        }

        // =========================================================================================
        // next episode
        // =========================================================================================

        bool HasNextPage { get { return args != null && (args.Queue != null || (engine != null && engine.HasNext)); } }

        void UpdateNextCard()
        {
            var show = HasNextPage && !nextDismissed && !PlayerSheet.IsOpen && !Blocked && (ended || (engine != null && engine.ShouldPromptNext));
            if (show)
            {
                nextCard.Set(args.Queue != null || engine == null ? null : engine.NextItem, countdown, args.Queue != null);
                if (nextCard.Visibility != Visibility.Visible)
                {
                    nextCard.Visibility = Visibility.Visible;
                    if (!controls.Visible) { promptHeld = true; nextCard.PlayButton.Focus(FocusState.Programmatic); }
                }
            }
            else
            {
                var was = nextCard.Visibility == Visibility.Visible;
                nextCard.Visibility = Visibility.Collapsed;
                // the card went away by itself (not through ApplyControls): the page takes the focus back so A pauses again
                if (was && promptHeld && skipButton.Visibility != Visibility.Visible && !PlayerSheet.IsOpen) { promptHeld = false; Focus(FocusState.Programmatic); }
            }
        }

        /// <summary>The next episode starts by itself: after enough of them in a row with nobody pressing anything, ask first.</summary>
        async Task AutoAdvanceAsync()
        {
            var settings = AppSession.Store.Current;
            stillWatching.Enabled = settings.AskStillWatching;
            stillWatching.Limit = settings.StillWatchingEpisodes;
            if (stillWatching.ShouldAsk) { ShowAsk(); return; }
            stillWatching.AutoplayStarted();
            await AdvanceAsync();
        }

        void ShowAsk()
        {
            if (asking || gone) return;
            asking = true;
            askedAtMs = clock.ElapsedMilliseconds;
            nextCard.Visibility = Visibility.Collapsed;
            askView.Show("Are you still watching?", "The last " + stillWatching.Autoplayed + " episodes started by themselves. Playback stops in a minute if nobody answers.", "Keep watching", "Stop");
            ApplyControls();
        }

        void HideAsk()
        {
            asking = false;
            askView.Hide();
            ApplyControls();
        }

        /// <summary>Pause, save the place and end the play session on the server (nothing keeps running); say why and offer to carry on.</summary>
        async Task HaltAsync(string message)
        {
            if (halting || gone || engine == null) return;
            halting = true;
            haltEnded = ended;
            haltAtPos = engine.PositionMs > 0 ? engine.PositionMs : lastPos;
            sleep.Clear();
            if (asking) { asking = false; askView.Hide(); }
            countdown = -1;
            // at the end of an episode the engine has already ended the session and kept what plays next
            if (!haltEnded) { try { await engine.StopAsync(); } catch (Exception) { /* the server times idle sessions out */ } }
            if (gone) return;
            haltView.Show(message, null, haltEnded ? (HasNextPage ? "Play next episode" : null) : "Resume", "Leave");
            ApplyControls();
        }

        async Task ResumeAfterHaltAsync()
        {
            haltView.Hide();
            halting = false;
            var next = haltEnded;
            haltEnded = false;
            ApplyControls();
            try
            {
                if (next) { ended = false; await AdvanceAsync(); }
                else await ReopenAsync(haltAtPos);
            }
            catch (Exception e) { if (!gone) status.Show(Say(e), (e as PlaybackApiException)?.Code); }
        }

        void OpenSleepMenu()
        {
            var film = lastItem != null && lastItem.Kind != "episode";
            ShowMenu("Sleep timer", () =>
            {
                var list = new List<MenuRow>();
                foreach (var c in SleepChoices.All)
                    list.Add(new MenuRow { Id = ((int)c).ToString(CultureInfo.InvariantCulture), Label = SleepChoices.Label(c, film), Selected = sleep.Choice == c });
                return list;
            }, row =>
            {
                int i;
                if (int.TryParse(row.Id, NumberStyles.Integer, CultureInfo.InvariantCulture, out i) && i >= 0 && i < SleepChoices.All.Length) sleep.Set((SleepChoice)i);
                RefreshChips();
            });
        }

        async Task AdvanceAsync()
        {
            if (advancing || engine == null) return;
            advancing = true;
            advancedFrom = lastItem;
            var ok = false;
            try
            {
                ok = await engine.NextAsync();
            }
            catch (Exception) { ok = false; }
            if (!ok) { advancedFrom = null; advancing = false; if (ended) Leave(); }
        }

        // =========================================================================================
        // the clock: hiding controls, countdown, stalls, restart notice
        // =========================================================================================

        async Task PollStageAsync(string sessionId)
        {
            stageBusy = true;
            try
            {
                var st = await api.StartStageAsync(sessionId);
                if (gone || sessionId != stepSession) return;
                var line = st == null ? null : st.Line();
                if (line == null) { stageDone = true; return; }   // an older server: the plain spinner stays
                stepLine = line;
                stageDone = st.Ready;
            }
            finally { stageBusy = false; }
        }

        void OnTick(object sender, object e)
        {
            if (gone || engine == null) return;
            var now = clock.ElapsedMilliseconds;
            var slowText = waitingSinceMs >= 0 && !startedPlaying && spinner.Visibility == Visibility.Visible ? SlowStartNotice.Message(now - waitingSinceMs, heavyFile, resumed) : null;
            if (slowText != null && slowNotice.Text != slowText) slowNotice.Text = slowText;
            slowNotice.Visibility = slowText != null ? Visibility.Visible : Visibility.Collapsed;
            var starting = !startedPlaying && spinner.Visibility == Visibility.Visible;
            if (starting && !stageDone && !stageBusy && stepSession != null && now - lastStageMs >= 1500) { lastStageMs = now; var _s = PollStageAsync(stepSession); }
            var stepText = starting ? stepLine : null;
            if (stepText != null && stepNotice.Text != stepText) stepNotice.Text = stepText;
            stepNotice.Visibility = stepText != null ? Visibility.Visible : Visibility.Collapsed;
            if (controls.Tick(now, engine.State == PlayerState.Playing, PlayerSheet.IsOpen)) ApplyControls();

            if (sleep.Due && !halting && !Blocked) { var _s = HaltAsync(SleepChoices.Ended); return; }
            if (asking && now - askedAtMs > StillWatching.AnswerSeconds * 1000L) { var _a = HaltAsync(SleepChoices.NoAnswer); return; }
            if (sleep.Label != lastSleepLabel && !controls.Visible) { lastSleepLabel = sleep.Label; RefreshChips(); }
            if (ended && HasNextPage && !nextDismissed && countdown >= 0 && !asking && !halting)
            {
                var left = PlaybackLogic.CountdownSeconds - (int)((now - endedAtMs) / 1000);
                if (left != countdown)
                {
                    countdown = Math.Max(0, left);
                    UpdateNextCard();
                    if (left <= 0) { var _ = AutoAdvanceAsync(); }
                }
            }
            else UpdateNextCard();

            // stuck loading in the middle of a film: if the server has gone, that is why; else open it again from here
            if (!IsOffline && engine.State == PlayerState.Buffering && lastPos > 0)
            {
                if (bufferingSinceMs == 0) bufferingSinceMs = now;
                else if (!stallChecking && now - bufferingSinceMs > 10_000) { stallChecking = true; var _ = CheckStallAsync(); }
            }
            else bufferingSinceMs = 0;

            if (!IsOffline && now - lastNoticePollMs > 15_000 && !noticePolling) { lastNoticePollMs = now; noticePolling = true; var _ = PollNoticeAsync(); }
            var nowSecs = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
            if (restartAtUnix.HasValue)
            {
                voteBanner.Hide();
                restartBanner.Show(RestartText.Banner(RestartText.SecondsLeft(restartAtUnix.Value, nowSecs)));
            }
            else if (updateNotice != null && UpdateVoteLogic.CanVote(updateNotice, nowSecs))
            {
                restartBanner.Hide();
                voteBanner.Show(updateNotice, myUpdateVote, nowSecs);
            }
            else if (updateNotice != null)
            {
                voteBanner.Hide();
                restartBanner.Show(UpdateVoteLogic.Line(updateNotice, nowSecs));
            }
            else { voteBanner.Hide(); restartBanner.Hide(); }
        }

        async Task PollNoticeAsync()
        {
            try
            {
                var n = await api.PlayerServerNoticeAsync(life.Token);
                restartAtUnix = n == null ? null : n.RestartAt;
                if (restartAtUnix.HasValue) warnedOfRestart = true;   // from now on, silence from the player means the session may be gone
                var u = n == null ? null : n.Update;
                if (u != null && u.State == "voting")
                {
                    // signed in: our own vote, and fresh counts
                    var mine = await api.PlayerUpdatePollAsync(life.Token);
                    if (mine != null) { if (mine.Update != null) u = mine.Update; myUpdateVote = mine.MyVote; }
                }
                updateNotice = u;
            }
            catch (Exception) { restartAtUnix = null; }
            noticePolling = false;
        }

        async Task CheckStallAsync()
        {
            try
            {
                var at = lastPos;
                var state = await api.PlayerServerStateAsync(life.Token);
                // slow: a busy server, the picture is only waiting and carries on by itself
                if (state == ServerState.Slow) { bufferingSinceMs = 0; stallChecking = false; return; }
                if (state == ServerState.Down) { if (!gone) BeginRestart(at); return; }
                if (engine != null && await engine.FailIfStoppedAsync()) return;   // an admin ended it: say so, don't open it again
                // the session died with the server's restart: a new one at the same place
                if (engine != null && await engine.SessionEndedAsync()) { await ResumeSessionAsync(true, 0, at); return; }
                if (warnedOfRestart) { await ResumeSessionAsync(false, ResumeAfterRestart.SilenceMs, at); return; }
                await Task.Delay(15_000, life.Token);
                if (!gone && engine != null && engine.State == PlayerState.Buffering && stallReopens < 2)
                {
                    stallReopens++;
                    await ReopenAsync(engine.PositionMs > 0 ? engine.PositionMs : at);
                }
            }
            catch (Exception) { }
            bufferingSinceMs = 0;
            stallChecking = false;
        }

        async Task HandleFailureAsync()
        {
            var at = lastPos;
            var state = ServerState.Up;
            if (IsOffline) state = ServerState.Up;   // a file on this device: the server has nothing to do with it
            else try { state = await api.PlayerServerStateAsync(life.Token); } catch (Exception) { state = ServerState.Up; }
            if (gone) return;
            if (state != ServerState.Up) { BeginRestart(at > 0 ? at : (args.StartMs ?? 0), state == ServerState.Slow); return; }
            if (!IsOffline && engine != null && await engine.SessionEndedAsync()) { await ResumeSessionAsync(true, 0, at > 0 ? at : (args.StartMs ?? 0)); return; }
            status.Show(engine != null && !string.IsNullOrEmpty(engine.FailureMessage) ? engine.FailureMessage : "Something went wrong while playing this.", engine?.FailureCode, engine != null && engine.CanTryAnotherVersion);
            ApplyControls();
        }

        async Task ReopenAsync(long? startMs)
        {
            if (engine == null) return;
            if (IsLive) { await engine.OpenChannelAsync(args.ChannelId); return; }
            if (IsOffline) { await StartOfflineAsync(); return; }
            if (IsYouTube)
            {
                // a live stream starts at the live edge; a video carries on from where it was (the server cuts the stream there)
                await engine.OpenYouTubeAsync(args.YouTubeId, !engine.LiveStream && startMs.HasValue && startMs.Value > 0 ? (double?)(startMs.Value / 1000.0) : null);
                return;
            }
            if (IsBook) { await StartBookAsync(startMs ?? (lastPos > 0 ? (long?)lastPos : null)); return; }
            var id = lastTitleId ?? args.TitleId;
            if (string.IsNullOrEmpty(id)) return;
            await engine.OpenAsync(id, new OpenOptions { StartMs = startMs });
        }

        /// <summary>
        /// The session is gone (the server said session_ended, or nothing came for 10 s after a restart warning): open a new
        /// one at the same place, backing off, and give up with a clear message after a few tries.
        /// </summary>
        async Task ResumeSessionAsync(bool endedByServer, long silentMs, long atMs)
        {
            if (resumeBusy || gone || engine == null) return;
            var d = ResumeAfterRestart.Decide(endedByServer, warnedOfRestart, silentMs, resumeTries, engine.PositionMs > 0 ? engine.PositionMs : atMs);
            if (d.Action == ResumeAfterRestart.Action.Wait) return;
            if (d.Action == ResumeAfterRestart.Action.GiveUp)
            {
                status.Show(ResumeAfterRestart.GiveUpText, null, false);
                ApplyControls();
                return;
            }
            resumeBusy = true;
            try
            {
                resumeTries++;
                resumed = true;
                if (d.DelayMs > 0) await Task.Delay((int)d.DelayMs, life.Token);
                if (!gone) await ReopenAsync(d.AtMs);
            }
            catch (Exception) { }
            resumeBusy = false;
        }

        /// <summary>The server went away (a restart or an update): say so calmly and carry on from here when it answers.</summary>
        void BeginRestart(long atMs, bool slow = false)
        {
            if (restartLoop || gone) return;
            restartLoop = true;
            var title = lastItem == null ? null : PlayerHeading.Heading(lastItem);
            restarting.Show(atMs, title, slow);
            ApplyControls();
            var _ = WaitForServerAsync(atMs);
        }

        async Task WaitForServerAsync(long atMs)
        {
            try
            {
                while (!gone)
                {
                    await Task.Delay(3000, life.Token);
                    var now = await api.PlayerServerStateAsync(life.Token);
                    if (now != ServerState.Up)
                    {
                        restarting.Show(atMs, lastItem == null ? null : PlayerHeading.Heading(lastItem), now == ServerState.Slow);
                        continue;
                    }
                    restarting.Hide();
                    restartLoop = false;
                    stallReopens = 0;
                    resumed = true;
                    ApplyControls();
                    await ReopenAsync(atMs);
                    return;
                }
            }
            catch (Exception) { }
            restartLoop = false;
        }

        // =========================================================================================
        // controls: showing, hiding, focus
        // =========================================================================================

        void Poke()
        {
            if (gone) return;
            var was = controls.Visible;
            controls.Poke(clock.ElapsedMilliseconds);
            if (!was) ApplyControls();
        }

        void ApplyControls()
        {
            if (gone) return;
            var blocked = Blocked;
            var show = controls.Visible && !PlayerSheet.IsOpen && !blocked;
            var was = chrome.Visibility == Visibility.Visible;
            var hadPrompt = promptHeld;
            chrome.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
            if (show && engine != null) chrome.SetClock(engine.PositionMs, engine.DurationMs);
            if (PlayerSheet.IsOpen || blocked) skipButton.Visibility = Visibility.Collapsed;
            else skipButton.Visibility = SkipShown ? Visibility.Visible : Visibility.Collapsed;
            LayoutFloaters();
            UpdateNextCard();
            if (blocked || PlayerSheet.IsOpen) return;
            if (show)
            {
                if (!was || !InsideChrome(FocusManager.GetFocusedElement() as DependencyObject)) chrome.FocusPlay();
            }
            else
            {
                // controls hidden: a Skip or Next episode prompt takes the focus (one A or Enter triggers it) unless the
                // focus is already on it; when it is gone the page itself takes the focus back, so A pauses again
                var promptButton = skipButton.Visibility == Visibility.Visible ? skipButton
                    : nextCard.Visibility == Visibility.Visible ? nextCard.PlayButton : null;
                promptHeld = PromptFocus.ShowsAlone(controls.Visible, false, false, skipButton.Visibility == Visibility.Visible, nextCard.Visibility == Visibility.Visible);
                if (promptButton != null)
                {
                    if (!OnPrompt(FocusManager.GetFocusedElement() as DependencyObject)) promptButton.Focus(FocusState.Programmatic);
                }
                else if (was || hadPrompt) Focus(FocusState.Programmatic);
            }
            if (show) promptHeld = false;
        }

        bool SkipShown
        {
            get
            {
                var k = engine == null ? SkipKind.None : engine.CurrentSkip.Kind;
                return (k == SkipKind.SkipIntro || k == SkipKind.SkipCredits) && k != skipDismissed;
            }
        }

        bool OnPrompt(DependencyObject d)
        {
            while (d != null)
            {
                if (ReferenceEquals(d, skipButton) || ReferenceEquals(d, nextCard)) return true;
                d = VisualTreeHelper.GetParent(d);
            }
            return false;
        }

        /// <summary>Back (B, Esc) while the prompt is alone on screen dismisses it and hands the player back; it stays dismissed.</summary>
        bool OnBackPressed()
        {
            var blocked = Blocked;
            if (gone || engine == null) return false;
            // Back inside the update vote gives the focus back to the video, it doesn't leave
            if (voteBanner.HasFocus()) { Focus(FocusState.Programmatic); return true; }
            if (!PromptFocus.ShowsAlone(controls.Visible, PlayerSheet.IsOpen, blocked, skipButton.Visibility == Visibility.Visible, nextCard.Visibility == Visibility.Visible)) return false;
            if (skipButton.Visibility == Visibility.Visible) skipDismissed = engine.CurrentSkip.Kind;
            else { nextDismissed = true; countdown = -1; UpdateNextCard(); }
            ApplyControls();
            return true;
        }

        bool InsideChrome(DependencyObject d)
        {
            while (d != null)
            {
                if (ReferenceEquals(d, chrome)) return true;
                d = VisualTreeHelper.GetParent(d);
            }
            return false;
        }

        // =========================================================================================
        // keys, mouse
        // =========================================================================================

        static int Horizontal(VirtualKey k)
        {
            if (k == VirtualKey.Left || k == VirtualKey.GamepadDPadLeft || k == VirtualKey.GamepadLeftThumbstickLeft) return -1;
            if (k == VirtualKey.Right || k == VirtualKey.GamepadDPadRight || k == VirtualKey.GamepadLeftThumbstickRight) return 1;
            return 0;
        }

        static bool Vertical(VirtualKey k)
        {
            return k == VirtualKey.Up || k == VirtualKey.Down || k == VirtualKey.GamepadDPadUp || k == VirtualKey.GamepadDPadDown
                || k == VirtualKey.GamepadLeftThumbstickUp || k == VirtualKey.GamepadLeftThumbstickDown;
        }

        bool keyFoundControlsHidden;
        long seekRunAt = -1;

        void OnKeyDown(object sender, KeyRoutedEventArgs e)
        {
            if (engine == null || PlayerSheet.IsOpen) return;
            if (Blocked) return;
            var k = e.Key;
            var onPage = ReferenceEquals(FocusManager.GetFocusedElement(), this);
            // a held key repeats its KeyDown: only the first may pause or play, or it flips straight back
            var repeat = e.KeyStatus.WasKeyDown;

            switch (k)
            {
                case (VirtualKey)250: // a remote's play key (VK_PLAY: UWP's VirtualKey has no name for it)
                case VirtualKey.Pause:
                    if (!repeat) engine.TogglePlayPause();
                    Poke(); e.Handled = true; return;
                case (VirtualKey)179: // the keyboard's play / pause key (VK_MEDIA_PLAY_PAUSE)
                    if (!repeat) engine.TogglePlayPause();
                    Poke(); e.Handled = true; return;
                case VirtualKey.GamepadRightShoulder:
                    Seek(30_000); e.Handled = true; return;
                case VirtualKey.GamepadLeftShoulder:
                    Seek(-10_000); e.Handled = true; return;
                case VirtualKey.GamepadMenu:
                case VirtualKey.GamepadView:
                    Poke(); e.Handled = true; return;
                case VirtualKey.F:
                case VirtualKey.F11:
                    ToggleFullScreen(); e.Handled = true; return;
                case VirtualKey.M:   // PC: shrink to the mini player (CanMinimise is false on a console)
                    if (CanMinimise && !PcInput.IsTextEntryFocused()) { Minimise(); e.Handled = true; }
                    return;
            }

            // the update vote has the focus: Left/Right move between its choices, A picks one (Back comes back to the video)
            if (voteBanner.HasFocus()) return;
            // the update vote is open and nothing else is up: Up goes to its choices
            if (onPage && keyFoundControlsHidden && voteBanner.Votable && (k == VirtualKey.Up || k == VirtualKey.GamepadDPadUp || k == VirtualKey.GamepadLeftThumbstickUp))
            { if (voteBanner.FocusFirst()) { e.Handled = true; return; } }

            // winding: after a Left/Right skip, every further Left/Right (tapped or held) keeps skipping while the bar
            // shows, instead of moving focus between the buttons; Up/Down/Select and 3 s of quiet end it
            var wind = Horizontal(k);
            var nowMs = clock.ElapsedMilliseconds;
            if (wind != 0 && (keyFoundControlsHidden || (seekRunAt >= 0 && nowMs - seekRunAt < 3000)))
            {
                seekRunAt = nowMs;
                Seek(wind * 10_000); e.Handled = true; return;
            }

            if (onPage || !controls.Visible)
            {
                if (k == VirtualKey.Enter || k == VirtualKey.GamepadA || k == VirtualKey.Space)
                {
                    if (onPage) { if (!repeat) engine.TogglePlayPause(); Poke(); e.Handled = true; }
                    return;
                }
                var dir = Horizontal(k);
                if (dir != 0) { Seek(dir * 10_000); e.Handled = true; return; }
                if (Vertical(k)) { Poke(); e.Handled = true; return; }
            }
        }

        /// <summary>A seek from the keys while the controls are hidden: a small note says how far and where.</summary>
        void Seek(long deltaMs)
        {
            if (engine == null || NoSeek) return;
            var target = PlaybackLogic.Seek(engine.PositionMs, deltaMs, engine.DurationMs);
            engine.SeekBy(deltaMs);
            toast.Show((deltaMs > 0 ? "+" : "−") + (Math.Abs(deltaMs) / 1000).ToString(CultureInfo.InvariantCulture) + " s · " + PlayerClock.Format(target), 900);
            if (controls.Visible) controls.Poke(clock.ElapsedMilliseconds);
        }

        static void ToggleFullScreen()
        {
            try
            {
                var v = ApplicationView.GetForCurrentView();
                if (v.IsFullScreenMode) v.ExitFullScreenMode(); else v.TryEnterFullScreenMode();
            }
            catch (Exception) { }
        }

        double lastPointerX = -1, lastPointerY = -1;

        void OnPointerMoved(object sender, PointerRoutedEventArgs e)
        {
            if (e.Pointer.PointerDeviceType != Windows.Devices.Input.PointerDeviceType.Mouse) return;
            var p = e.GetCurrentPoint(Root).Position;
            if (Math.Abs(p.X - lastPointerX) + Math.Abs(p.Y - lastPointerY) < 6) return;
            lastPointerX = p.X; lastPointerY = p.Y;
            Poke();
        }

        void OnSurfaceTapped(object sender, TappedRoutedEventArgs e)
        {
            if (engine == null || PlayerSheet.IsOpen) return;
            if (controls.Visible && engine.State == PlayerState.Playing) { controls.Hide(); ApplyControls(); }
            else Poke();
        }

        void OnSurfaceDoubleTapped(object sender, DoubleTappedRoutedEventArgs e)
        {
            if (engine == null || PlayerSheet.IsOpen) return;
            var x = e.GetPosition(surface).X;
            Seek(x < surface.ActualWidth / 2 ? -10_000 : 10_000);
        }

        // =========================================================================================
        // chips and menus
        // =========================================================================================

        void RefreshChips()
        {
            chrome.TopChips.Children.Clear();
            var s = engine == null ? null : engine.Session;
            if (s == null) return;
            if (CanMinimise) AddChip("Minimise", Minimise);
            AddChip(sleep.Label ?? "Sleep timer", OpenSleepMenu, sleep.Choice != SleepChoice.Off);
            if (IsLive) return; // a channel has no tracks to choose, chapters or versions (Live TV has its own party later)
            if (IsYouTube)
            {
                // a video's channel (Android's YouTube player has the same chip)
                var channel = engine.YouTube == null ? null : engine.YouTube.ChannelId;
                if (!string.IsNullOrEmpty(channel)) AddChip("Channel", () => ShellPage.Current.Go(RouteTable.YouTubeChannel, channel));
                AddChip("Stats", OpenStats);
                return;
            }
            if (IsBook)
            {
                if (s.Chapters.Count > 1) AddChip("Chapters", OpenChaptersMenu);
                return;
            }
            AddChip("Audio", OpenAudioMenu);
            AddChip("Subtitles", OpenSubtitleMenu);
            // lowered by the server: the way back is one press
            if (s.Quality != null && s.Quality.Automatic) AddChip("Original quality", () => { var _ = engine.ChooseQualityAsync(PlayerQuality.BackToOriginal); }, true);
            if (s.Quality != null) AddChip("Quality", OpenQualityMenu);
            if (s.Chapters.Count > 1) AddChip("Chapters", OpenChaptersMenu);
            if (s.Versions.Count > 1) AddChip("Version", OpenVersionMenu);
            AddChip(PartyText.ChipLabel(party == null ? null : party.Party), OpenParty, party != null);
            AddChip("Connection", OpenConnection);
            AddChip("Stats", OpenStats);
        }

        void AddChip(string label, Action open, bool selected = false)
        {
            var chip = PlayerChrome.Chip(label, selected);
            chip.Click += (s, e) => { lastChip = chip; open(); };
            chrome.TopChips.Children.Add(chip);
        }

        void SheetClosed()
        {
            if (gone) return;
            Poke();
            ApplyControls();
            if (!(lastChip != null && lastChip.Focus(FocusState.Programmatic))) chrome.FocusPlay();
        }

        void ShowMenu(string title, Func<List<MenuRow>> rows, Action<MenuRow> chosen, double width = 620)
        {
            PlayerMenuSheet.Show(title, rows, chosen, SheetClosed, width);
            ApplyControls();
        }

        void OpenAudioMenu()
        {
            ShowMenu("Audio", () =>
            {
                var list = new List<MenuRow>();
                var audio = engine == null ? new List<TrackChoice>() : engine.AudioChoices();
                for (var i = 0; i < audio.Count; i++)
                    list.Add(new MenuRow { Id = "a:" + audio[i].Index.ToString(CultureInfo.InvariantCulture), Label = audio[i].Label, Selected = audio[i].Selected, Section = i == 0 ? "Audio" : null });
                // AI dubbing: only when the server has it on for this profile
                var dub = engine == null ? null : engine.DubMenu();
                if (dub != null && dub.Languages.Count > 0)
                {
                    list.Add(new MenuRow { Id = "d:off", Label = "Original sound", Selected = dub.Active == null, Section = "Dub into (AI voices)" });
                    foreach (var l in dub.Languages)
                        list.Add(new MenuRow { Id = "d:" + l.Code, Label = l.Name, Selected = DubLogic.SameLanguage(dub.Active, l.Code) });
                    list.Add(new MenuRow { Id = "m:" + DubLogic.MixDuck, Label = DubLogic.MixName(DubLogic.MixDuck), Selected = dub.Mix == DubLogic.MixDuck, KeepOpen = true, Section = "Dub sound" });
                    list.Add(new MenuRow { Id = "m:" + DubLogic.MixVoice, Label = DubLogic.MixName(DubLogic.MixVoice), Selected = dub.Mix == DubLogic.MixVoice, KeepOpen = true });
                    if (!string.IsNullOrEmpty(dub.Line)) list.Add(new MenuRow { Id = "x:line", Label = dub.Line, KeepOpen = true });
                }
                var speeds = MenuRows.Speeds(PlaybackEngine.Speeds, engine == null ? 1.0 : engine.Speed);
                for (var i = 0; i < speeds.Count; i++)
                {
                    speeds[i].Id = "s:" + speeds[i].Id;
                    speeds[i].Section = i == 0 ? "Speed" : null;
                }
                list.AddRange(speeds);
                return list;
            }, async row =>
            {
                if (engine == null) return;
                try
                {
                    if (row.Id.StartsWith("a:", StringComparison.Ordinal)) await engine.SelectAudioAsync(int.Parse(row.Id.Substring(2), CultureInfo.InvariantCulture));
                    else if (row.Id.StartsWith("s:", StringComparison.Ordinal)) engine.SetSpeed(double.Parse(row.Id.Substring(2), CultureInfo.InvariantCulture));
                    else if (row.Id == "d:off") await engine.SelectDubAsync(null);
                    else if (row.Id.StartsWith("d:", StringComparison.Ordinal)) await engine.SelectDubAsync(row.Id.Substring(2));
                    else if (row.Id.StartsWith("m:", StringComparison.Ordinal)) await engine.SelectDubMixAsync(row.Id.Substring(2));
                }
                catch (Exception) { }
            }, 760);
        }

        void OpenSubtitleMenu()
        {
            ShowMenu("Subtitles", () =>
            {
                var list = new List<MenuRow>();
                if (engine == null) return list;
                var choices = engine.SubtitleChoices();
                // Timing first: right there after picking a track, not at the end of a long list.
                var timing = choices.Any(c => c.Selected && c.Text != null);
                if (timing) list.AddRange(MenuRows.TimingRows(engine.SubtitleOffsetMs));
                for (var i = 0; i < choices.Count; i++)
                    list.Add(new MenuRow { Id = "c:" + i.ToString(CultureInfo.InvariantCulture), Label = choices[i].Label, Selected = choices[i].Selected, Section = timing && i == 0 ? "Subtitles" : null });
                if (subtitleSearchOn) list.Add(new MenuRow { Id = MenuRows.SubtitleFind, Label = "Find subtitles…", Section = "More" });
                return list;
            }, async row =>
            {
                if (engine == null) return;
                try
                {
                    switch (row.Id)
                    {
                        case MenuRows.SubtitleEarlier: engine.NudgeSubtitles(-SubtitleTiming.Step); return;
                        case MenuRows.SubtitleLater: engine.NudgeSubtitles(SubtitleTiming.Step); return;
                        case MenuRows.SubtitleReset: engine.NudgeSubtitles(0); return;
                        case MenuRows.SubtitleFind: OpenFindSubtitles(); return;
                    }
                    if (row.Id.StartsWith("c:", StringComparison.Ordinal))
                    {
                        var choices = engine.SubtitleChoices();
                        var i = int.Parse(row.Id.Substring(2), CultureInfo.InvariantCulture);
                        if (i >= 0 && i < choices.Count) await engine.SelectSubtitleAsync(choices[i]);
                    }
                }
                catch (Exception) { }
            });
        }

        void OpenChaptersMenu()
        {
            ShowMenu("Chapters", () => engine == null || engine.Session == null ? new List<MenuRow>() : MenuRows.Chapters(engine.Session.Chapters, engine.PositionMs), row =>
            {
                if (engine == null || engine.Session == null) return;
                int i;
                if (int.TryParse(row.Id, NumberStyles.Integer, CultureInfo.InvariantCulture, out i) && i >= 0 && i < engine.Session.Chapters.Count)
                    engine.SeekToChapter(engine.Session.Chapters[i]);
            });
        }

        void OpenQualityMenu()
        {
            ShowMenu("Quality", () => engine == null || engine.Session == null ? new List<MenuRow>() : PlayerQuality.Rows(engine.Session.Quality), async row =>
            {
                if (engine == null) return;
                try { await engine.ChooseQualityAsync(row.Id); } catch (Exception) { }
            }, 760);
        }

        void OpenVersionMenu()
        {
            ShowMenu("Version", () => engine == null || engine.Session == null ? new List<MenuRow>() : MenuRows.Versions(engine.Session.Versions, engine.Session.FileId), async row =>
            {
                if (engine == null) return;
                try { await engine.SelectVersionAsync(row.Id); } catch (Exception) { }
            }, 900);
        }

        // ---- find subtitles ----

        void OpenFindSubtitles()
        {
            var id = lastTitleId ?? args.TitleId;
            var lang = SubtitleFinderLogic.DefaultLanguage(preferredSubtitleLanguage, CultureInfo.CurrentUICulture.TwoLetterISOLanguageName);
            findSheet = FindSubtitlesPanel.Show(api, id, lang, DownloadSubtitleAsync, SheetClosed);
            ApplyControls();
        }

        async Task<string> DownloadSubtitleAsync(SubtitleHit hit)
        {
            try
            {
                var s = engine.Session;
                if (s == null) return "Nothing is playing.";
                var titleId = s.Title.Id;
                var before = s.Subtitles.Select(t => t.Index).ToList();
                var pos = engine.PositionMs;
                var audio = engine.AudioChoices().FirstOrDefault(c => c.Selected);
                await api.DownloadSubtitleAsync(titleId, hit.OsFileId, hit.Language, s.FileId);
                // a new session shows the new track; it starts where this one is
                await engine.OpenAsync(titleId, new OpenOptions { StartMs = pos, FileId = s.FileId, AudioIndex = audio == null ? (int?)null : audio.Index, AutoSubtitles = false });
                if (engine.State == PlayerState.Failed) return engine.FailureMessage ?? "Could not restart the video.";
                var added = SubtitleFinderLogic.PickDownloaded(before, engine.Session.Subtitles);
                if (added != null)
                {
                    var choice = engine.SubtitleChoices().FirstOrDefault(c => c.Text != null && c.Index == added.Index);
                    if (choice != null) await engine.SelectSubtitleAsync(choice);
                }
                if (findSheet != null) findSheet.Close();
                return null;
            }
            catch (Exception e) { return SubtitleFinderLogic.ErrorMessage(e); }
        }

        // ---- watch together ----

        void OpenStats()
        {
            if (engine == null) return;
            StatsPanel.Show(engine, SheetClosed);
            ApplyControls();
        }

        void OpenConnection()
        {
            ConnectionPanel.Show(api, lastTitleId ?? args.TitleId, SheetClosed);
            ApplyControls();
        }

        void OpenParty()
        {
            partyPanel = PartyPanel.Show(party == null ? null : party.Party, StartPartyAsync, LeaveParty, p => api.PartyLink(p.Code), SheetClosed);
            ApplyControls();
        }

        async Task<string> StartPartyAsync()
        {
            try
            {
                var p = await api.CreatePartyAsync(lastTitleId ?? args.TitleId, engine.PositionMs, !engine.IsPaused);
                AttachParty(p);
                if (partyPanel != null) partyPanel.Update(p);
                return null;
            }
            catch (Exception e) { return Say(e); }
        }

        void AttachParty(Party joined)
        {
            DetachParty();
            party = new PartySession(api, new EnginePartyPlayer(engine), joined);
            partyCts = new CancellationTokenSource();
            party.Updated += p =>
            {
                if (gone) return;
                RefreshChips();
                if (partyPanel != null) partyPanel.Update(p);
            };
            party.Disconnected += e =>
            {
                if (gone) return;
                party = null;
                RefreshChips();
                toast.Show("The watch party ended.", 3000);
            };
            var run = party;
            var _ = RunPartyAsync(run, partyCts.Token);
            RefreshChips();
        }

        static async Task RunPartyAsync(PartySession p, CancellationToken ct)
        {
            try { await p.RunAsync(ct); } catch (Exception) { }
        }

        void DetachParty()
        {
            if (partyCts != null) partyCts.Cancel();
            partyCts = null;
            party = null;
        }

        void LeaveParty()
        {
            var p = party;
            DetachParty();
            if (p != null) { var _ = LeaveQuietly(p); }
            RefreshChips();
        }

        void LeavePartyQuietly()
        {
            var p = party;
            DetachParty();
            if (p != null) { var _ = LeaveQuietly(p); }
        }

        static async Task LeaveQuietly(PartySession p)
        {
            try { await p.LeaveAsync(); } catch (Exception) { }
        }
    }
}
