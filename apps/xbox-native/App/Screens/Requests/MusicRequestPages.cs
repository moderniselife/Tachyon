using System;
using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.RequestScreens
{
    /// <summary>
    /// An artist's or album's page for music the server doesn't have (MusicArtistToRequestScreen and MusicAlbumToRequestScreen in Android's
    /// MusicToRequest.kt): their popular songs, albums and singles, and Request for the artist, each album or a single song. The parameter
    /// is the MusicBrainz id. Search, Discover and the Requests screen's Music tab open them.
    /// </summary>
    public abstract class MusicRequestPageBase : Page
    {
        readonly StackPanel body = new StackPanel { Spacing = 24, Padding = new Thickness(0, 24, 0, 120) };
        internal readonly RequestUi.FocusKeeper Focus = new RequestUi.FocusKeeper();
        protected MusicToRequestVm Vm;
        string mbid;
        bool focusedOnce;

        protected abstract bool IsAlbum { get; }

        protected MusicRequestPageBase()
        {
            NavigationCacheMode = NavigationCacheMode.Disabled;
            Content = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle"), Content = body };
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            Detach();
            mbid = e.Parameter as string ?? "";
            Vm = new MusicToRequestVm(AppSession.Api, mbid, IsAlbum);
            Vm.PropertyChanged += OnVm;
            focusedOnce = false;
            Render();
            _ = Vm.StartAsync();
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e) => Detach();

        void Detach()
        {
            if (Vm != null) Vm.PropertyChanged -= OnVm;
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        bool Loaded => IsAlbum ? Vm.AlbumPage != null : Vm.Artist != null;

        void Render()
        {
            var keep = Focus.Current();
            Focus.Clear();
            body.Children.Clear();
            if (!Loaded)
            {
                if (Vm.LoadError != null)
                {
                    var view = new ErrorView { Message = Vm.LoadError, Height = 240, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
                    view.Retry += (s, e) => _ = Vm.StartAsync();
                    body.Children.Add(view);
                }
                else body.Children.Add(new Grid { Height = 200, Children = { new Spinner() } });
                return;
            }
            Build(body);
            var first = keep ?? (focusedOnce ? null : "head");
            focusedOnce = true;
            if (first != null) { var idle = Dispatcher.RunIdleAsync(a => { if (!Focus.Restore(first)) Focus.FocusFirst(); }); }
        }

        protected abstract void Build(StackPanel body);

        // ---- pieces ----

        protected FrameworkElement Head(string image, bool round, string title, string meta, UIElement action)
        {
            var head = new Grid { ColumnSpacing = 32, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var art = RequestUi.Thumb(image, title, 200, 200, 400);
            head.Children.Add(art);
            var text = new StackPanel { Spacing = 10, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(new TextBlock { Text = title, Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), TextWrapping = TextWrapping.WrapWholeWords, MaxLines = 2 });
            if (!string.IsNullOrEmpty(meta)) text.Children.Add(new TextBlock { Text = meta, Style = RequestUi.Res<Style>("MetaStyle") });
            if (action != null) text.Children.Add(action);
            if (Vm.Error != null) text.Children.Add(RequestUi.Note(Vm.Error, 0));
            Grid.SetColumn(text, 1);
            head.Children.Add(text);
            return head;
        }

        /// <summary>In your library, already asked for (its status), or a Request button.</summary>
        protected UIElement AskControl(bool inLibrary, string asked, string label, string key, Action ask, string focusKey, bool primary)
        {
            if (inLibrary) return RequestUi.StatusDot("ready", "In your library");
            if (asked != null) return RequestUi.StatusDot(RqLogic.Tone(asked), RqLogic.StatusLabel(asked));
            var b = RequestUi.Pill(Vm.Pending == key ? "Requesting…" : label, ask, primary, Vm.Pending == null);
            Focus.Reg(focusKey, b);
            return b;
        }

        protected FrameworkElement SongLine(RqMusicSong song, int n, bool withAlbum)
        {
            var row = new Grid { ColumnSpacing = 20, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(56) });
            if (withAlbum) row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var col = 0;
            var num = new TextBlock { Text = n.ToString(), Style = RequestUi.Res<Style>("MetaStyle"), VerticalAlignment = VerticalAlignment.Center };
            row.Children.Add(num);
            if (withAlbum)
            {
                var art = RequestUi.Thumb(song.Cover, song.Title, 64, 64, 128);
                Grid.SetColumn(art, ++col);
                row.Children.Add(art);
            }
            var text = new StackPanel { Spacing = 4, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(new TextBlock { Text = song.Title, Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), TextTrimming = TextTrimming.CharacterEllipsis, TextWrapping = TextWrapping.NoWrap });
            var meta = RqLogic.SongMeta(song, withAlbum);
            if (meta.Length > 0) text.Children.Add(new TextBlock { Text = meta, Style = RequestUi.Res<Style>("MetaStyle"), TextTrimming = TextTrimming.CharacterEllipsis });
            Grid.SetColumn(text, ++col);
            row.Children.Add(text);
            var ask = AskControl(song.InLibrary, Vm.AskedStatus(song.Id, song.Requested), "Request", song.Id, () => _ = Vm.RequestAsync("track", song.Id, song.Id), "song:" + song.Id, false);
            Grid.SetColumn((FrameworkElement)ask, ++col);
            row.Children.Add(ask);
            return row;
        }

        protected FrameworkElement AlbumCard(RqMusicAlbum a)
        {
            var tag = a.InLibrary ? "In your library" : a.Requested != null ? RqLogic.StatusLabel(a.Requested) : null;
            var text = new StackPanel { Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(new TextBlock { Text = a.Title, Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), TextTrimming = TextTrimming.CharacterEllipsis, TextWrapping = TextWrapping.NoWrap });
            var meta = string.Join(" · ", System.Linq.Enumerable.Where(new[] { a.Year?.ToString(), a.Type != "Album" && !string.IsNullOrWhiteSpace(a.Type) ? a.Type : null }, x => !string.IsNullOrEmpty(x)));
            if (meta.Length > 0) text.Children.Add(new TextBlock { Text = meta, Style = RequestUi.Res<Style>("MetaStyle") });
            if (tag != null) text.Children.Add(RequestUi.StatusDot(a.InLibrary ? "ready" : RqLogic.Tone(a.Requested), tag));
            var inner = new Grid { ColumnSpacing = 24 };
            inner.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            inner.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            inner.Children.Add(RequestUi.Thumb(a.Cover, a.Title, 96, 96, 200));
            Grid.SetColumn(text, 1);
            inner.Children.Add(text);
            var hit = new Button { Style = RequestUi.Res<Style>("CardButtonStyle"), Content = inner, HorizontalAlignment = HorizontalAlignment.Stretch, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            hit.Click += (s, e) => ShellPage.Current?.Go(RequestRoutes.MusicAlbum, a.Mbid);
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(hit, string.Join(", ", System.Linq.Enumerable.Where(new[] { a.Title, a.Year?.ToString(), tag }, x => !string.IsNullOrEmpty(x))));
            Focus.Reg("album:" + a.Mbid, hit);
            return hit;
        }

        protected void Albums(StackPanel body, string title, System.Collections.Generic.List<RqMusicAlbum> albums)
        {
            if (albums == null || albums.Count == 0) return;
            body.Children.Add(RequestUi.Heading(title));
            foreach (var a in albums) body.Children.Add(AlbumCard(a));
        }
    }

    public sealed partial class MusicArtistRequestPage : MusicRequestPageBase
    {
        protected override bool IsAlbum => false;

        protected override void Build(StackPanel body)
        {
            var p = Vm.Artist;
            var asked = Vm.AskedStatus("artist", p.Requested);
            var action = new StackPanel { Spacing = 6 };
            action.Children.Add(AskControl(false, asked, "Request every album", "artist", () => _ = Vm.RequestAsync("artist", p.Artist.Mbid, "artist"), "head", true));
            if (asked == null) action.Children.Add(new TextBlock { Text = "And new ones as they come out", Style = RequestUi.Res<Style>("MetaStyle") });
            body.Children.Add(Head(p.Artist.Image, true, p.Artist.Name, string.Join(" · ", System.Linq.Enumerable.Where(new[] { "Artist", p.Artist.Disambiguation, p.Artist.Country }, x => !string.IsNullOrEmpty(x))), action));

            if (p.Songs.Count > 0)
            {
                body.Children.Add(RequestUi.Heading("Popular songs"));
                for (var i = 0; i < p.Songs.Count; i++) body.Children.Add(SongLine(p.Songs[i], i + 1, true));
            }
            Albums(body, "Albums", p.Albums);
            Albums(body, "Singles and EPs", p.Singles);
            Albums(body, "Live, compilations and soundtracks", p.OtherAlbums);
            if (p.Songs.Count == 0 && p.Albums.Count == 0 && p.Singles.Count == 0 && p.OtherAlbums.Count == 0)
                body.Children.Add(RequestUi.Note("MusicBrainz lists nothing by them yet."));
        }
    }

    public sealed partial class MusicAlbumRequestPage : MusicRequestPageBase
    {
        protected override bool IsAlbum => true;

        protected override void Build(StackPanel body)
        {
            var p = Vm.AlbumPage;
            var a = p.Album;
            var meta = string.Join(" · ", System.Linq.Enumerable.Where(new[]
            {
                string.IsNullOrWhiteSpace(a.Artist) ? null : a.Artist, a.Year?.ToString(), string.IsNullOrWhiteSpace(a.Type) ? null : a.Type,
                p.Songs.Count > 0 ? p.Songs.Count + " songs" : null,
            }, x => !string.IsNullOrEmpty(x)));
            var action = AskControl(a.InLibrary, Vm.AskedStatus("album", a.Requested), "Request album", "album", () => _ = Vm.RequestAsync("album", a.Mbid, "album"), "head", true);
            body.Children.Add(Head(a.Cover, false, a.Title, meta, action));
            if (p.Songs.Count > 0)
            {
                body.Children.Add(RequestUi.Heading("Songs"));
                for (var i = 0; i < p.Songs.Count; i++) body.Children.Add(SongLine(p.Songs[i], p.Songs[i].Position ?? (i + 1), false));
            }
        }
    }
}
