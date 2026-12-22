using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.MusicScreens
{
    /// <summary>
    /// One album (AlbumScreen in Android's MusicScreens.kt): its cover, artist (opens the artist), year, genre and length, Play and
    /// Shuffle, and the tracks (press one to play the album from there). The parameter is the album id.
    /// </summary>
    public sealed partial class AlbumPage : Page
    {
        readonly StackPanel body = new StackPanel { Spacing = 20, Padding = new Thickness(0, 24, 0, 120) };
        readonly RequestUi.FocusKeeper focus = new RequestUi.FocusKeeper();
        MusicDetailVm<AlbumDetail> vm;
        string albumId;
        bool focusedOnce;

        public AlbumPage()
        {
            NavigationCacheMode = NavigationCacheMode.Disabled;
            Content = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle"), Content = body };
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            Detach();
            albumId = e.Parameter as string;
            vm = new MusicDetailVm<AlbumDetail>(() => AppSession.Api.AlbumAsync(albumId));
            vm.PropertyChanged += OnVm;
            focusedOnce = false;
            Render();
            _ = vm.StartAsync();
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e) => Detach();

        void Detach()
        {
            if (vm != null) vm.PropertyChanged -= OnVm;
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        async void Play(bool shuffle, string trackId = null)
        {
            var problem = await MusicPlayer.Instance.PlayAlbumAsync(albumId, shuffle, trackId);
            if (problem != null) await TDialog.ConfirmAsync("Can't play this", problem, "OK", "Close");
        }

        void Render()
        {
            focus.Clear();
            body.Children.Clear();
            var a = vm.Value;
            if (a == null)
            {
                if (vm.Error != null)
                {
                    var view = new ErrorView { Message = vm.Error, Height = 240, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
                    view.Retry += (s, e) => _ = vm.StartAsync();
                    body.Children.Add(view);
                }
                else body.Children.Add(new Grid { Height = 200, Children = { new Spinner() } });
                return;
            }

            var head = new Grid { ColumnSpacing = 32, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            head.Children.Add(MusicUi.Cover(a.Art, a.Title, 240));
            var text = new StackPanel { Spacing = 10, VerticalAlignment = VerticalAlignment.Bottom };
            text.Children.Add(new TextBlock { Text = a.Title, Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), TextWrapping = TextWrapping.WrapWholeWords, MaxLines = 2 });
            if (!string.IsNullOrWhiteSpace(a.Artist))
            {
                if (a.ArtistId != null)
                {
                    var artistId = a.ArtistId;
                    var artist = RequestUi.Pill(a.Artist, () => ShellPage.Current?.Go(RouteTable.ArtistDetail, artistId), false);
                    focus.Reg("artist", artist);
                    text.Children.Add(artist);
                }
                else text.Children.Add(new TextBlock { Text = a.Artist, Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("AccentBrush") });
            }
            text.Children.Add(new TextBlock { Text = MusicLogic.AlbumMeta(a), Style = RequestUi.Res<Style>("MetaStyle") });
            var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, Margin = new Thickness(0, 8, 0, 0) };
            var play = RequestUi.Pill("Play", () => Play(false));
            focus.Reg("play", play);
            buttons.Children.Add(play);
            var shuffle = RequestUi.Pill("Shuffle", () => Play(true), false);
            focus.Reg("shuffle", shuffle);
            buttons.Children.Add(shuffle);
            var addAll = RequestUi.Pill("Add to playlist", () => MusicUi.AddToPlaylist(a.Tracks.ConvertAll(t => t.Id)), false, a.Tracks.Count > 0);
            focus.Reg("addall", addAll);
            buttons.Children.Add(addAll);
            text.Children.Add(buttons);
            Grid.SetColumn(text, 1);
            head.Children.Add(text);
            body.Children.Add(head);

            foreach (var t in a.Tracks) body.Children.Add(TrackRow(a, t));

            if (!focusedOnce)
            {
                focusedOnce = true;
                var idle = Dispatcher.RunIdleAsync(x => focus.Restore("play"));
            }
        }

        FrameworkElement TrackRow(AlbumDetail a, MusicTrack t)
        {
            var name = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
            name.Children.Add(new TextBlock
            {
                Text = t.Title, Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"),
                TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis,
            });
            var by = MusicLogic.TrackArtist(t, a.Artist);
            if (by != null) name.Children.Add(new TextBlock { Text = by, Style = RequestUi.Res<Style>("MetaStyle"), TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis });

            var inner = new Grid { ColumnSpacing = 24, Padding = new Thickness(8, 4, 8, 4) };
            inner.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(72) });
            inner.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            inner.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            inner.Children.Add(new TextBlock { Text = MusicLogic.TrackNumber(t, a.Discs), Style = RequestUi.Res<Style>("MetaStyle"), VerticalAlignment = VerticalAlignment.Center });
            Grid.SetColumn(name, 1);
            inner.Children.Add(name);
            if (t.DurationMs.HasValue)
            {
                var time = new TextBlock { Text = Tachyon.Core.PlayerUi.PlayerClock.Format(t.DurationMs.Value), Style = RequestUi.Res<Style>("MetaStyle"), VerticalAlignment = VerticalAlignment.Center };
                Grid.SetColumn(time, 2);
                inner.Children.Add(time);
            }
            var hit = new Button
            {
                Style = RequestUi.Res<Style>("CardButtonStyle"), Content = inner, HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
            };
            var id = t.Id;
            hit.Click += (s, e) => Play(false, id);
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(hit, t.Title);
            var add = RequestUi.Pill("Add to playlist", () => MusicUi.AddToPlaylist(new[] { id }), false);
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(add, "Add " + t.Title + " to a playlist");
            var row = new Grid { ColumnSpacing = 16, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.Children.Add(hit);
            Grid.SetColumn(add, 1);
            row.Children.Add(add);
            return row;
        }
    }
}
