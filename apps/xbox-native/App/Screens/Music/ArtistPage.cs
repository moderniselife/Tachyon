using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Home;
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
    /// One artist (ArtistScreen in Android's MusicScreens.kt): their name, how many albums and tracks, Play all and Shuffle,
    /// and their albums. The parameter is the artist id.
    /// </summary>
    public sealed partial class ArtistPage : Page
    {
        readonly StackPanel body = new StackPanel { Spacing = 28, Padding = new Thickness(0, 24, 0, 120) };
        readonly RequestUi.FocusKeeper focus = new RequestUi.FocusKeeper();
        MusicDetailVm<ArtistDetail> vm;
        string artistId;
        bool focusedOnce;

        public ArtistPage()
        {
            NavigationCacheMode = NavigationCacheMode.Disabled;
            Content = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle"), Content = body };
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            Detach();
            artistId = e.Parameter as string;
            vm = new MusicDetailVm<ArtistDetail>(() => AppSession.Api.ArtistAsync(artistId));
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

        async void Play(bool shuffle)
        {
            var problem = await MusicPlayer.Instance.PlayArtistAsync(artistId, shuffle);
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
            head.Children.Add(MusicUi.Cover(a.Art, a.Name, 200, true));
            var text = new StackPanel { Spacing = 10, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(new TextBlock { Text = a.Name, Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), TextWrapping = TextWrapping.WrapWholeWords, MaxLines = 2 });
            text.Children.Add(new TextBlock { Text = MusicLogic.ArtistMeta(a), Style = RequestUi.Res<Style>("MetaStyle") });
            var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, Margin = new Thickness(0, 8, 0, 0) };
            var all = RequestUi.Pill("Play all", () => Play(false));
            focus.Reg("play", all);
            buttons.Children.Add(all);
            var shuffle = RequestUi.Pill("Shuffle", () => Play(true), false);
            focus.Reg("shuffle", shuffle);
            buttons.Children.Add(shuffle);
            text.Children.Add(buttons);
            Grid.SetColumn(text, 1);
            head.Children.Add(text);
            body.Children.Add(head);

            if (a.Albums.Count > 0)
            {
                var flow = new FlowPanel { HorizontalGap = 0, VerticalGap = 0, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
                foreach (var al in a.Albums)
                    flow.Children.Add(new MusicTile(MusicTileItem.Album(al), item => ShellPage.Current?.Go(RouteTable.AlbumDetail, item.Id)));
                body.Children.Add(flow);
            }

            if (!focusedOnce)
            {
                focusedOnce = true;
                var idle = Dispatcher.RunIdleAsync(x => focus.Restore("play"));
            }
        }
    }
}
