using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.YouTubeScreens
{
    /// <summary>One YouTube channel's recent videos (YouTubeChannelScreen in Android's ui/YouTube.kt). The parameter is the channel id.</summary>
    public sealed partial class ChannelVideosPage : Page
    {
        readonly ScrollViewer scroll = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle") };
        readonly StackPanel body = new StackPanel { Spacing = 28, Padding = new Thickness(0, 24, 0, 120) };
        YouTubeChannelVm vm;
        bool focused;

        public ChannelVideosPage()
        {
            NavigationCacheMode = NavigationCacheMode.Enabled;
            scroll.Content = body;
            Content = scroll;
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            var id = e.Parameter as string;
            if (vm != null && vm.Id == id) return; // coming back from a video
            if (vm != null) vm.PropertyChanged -= OnVm;
            vm = new YouTubeChannelVm(AppSession.Api, id);
            vm.PropertyChanged += OnVm;
            focused = false;
            Render();
            _ = vm.StartAsync();
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        void Render()
        {
            body.Children.Clear();
            var head = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 20, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            var avatar = vm.Page?.Channel?.Avatar;
            if (!string.IsNullOrEmpty(avatar))
            {
                var s = AppSession.Store.Current;
                var pic = new Grid { Width = 88, Height = 88 };
                pic.Children.Add(new ArtBox { ImageUrl = Urls.Media(s.ServerUrl, avatar, s.Token), Title = "", DecodeWidth = 200 });
                RoundedClip.Apply(pic, 44);
                head.Children.Add(pic);
            }
            head.Children.Add(new TextBlock
            {
                Text = vm.Name, Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), VerticalAlignment = VerticalAlignment.Center,
            });
            body.Children.Add(head);
            if (vm.Error != null)
            {
                var err = new ErrorView { Message = vm.Error, Height = 300, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
                err.Retry += (s, e) => _ = vm.StartAsync();
                body.Children.Add(err);
            }
            else if (vm.Loading && vm.Page == null)
            {
                var g = new Grid { Height = 240 };
                g.Children.Add(new Spinner());
                body.Children.Add(g);
            }
            else if (vm.Page != null && vm.Page.Items.Count == 0) body.Children.Add(RequestUi.Note("Nothing here yet."));
            else if (vm.Page != null)
            {
                var flow = YouTubeCards.Flow(vm.Page.Items);
                body.Children.Add(flow);
                var first = flow.Children.Count > 0 ? flow.Children[0] as LandscapeCard : null;
                if (first != null && !focused) { focused = true; var idle = Dispatcher.RunIdleAsync(a => first.Focus()); }
            }
        }
    }
}
