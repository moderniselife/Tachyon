using Tachyon.Core;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.LiveScreens
{
    /// <summary>
    /// Live TV (LiveTvScreen in Android's LiveScreens.kt): the channel list and the guide grid behind two chips. Playing a
    /// channel opens the player route with the channel's id; leaving the player returns here, to the same place. The parameter
    /// is RouteTable.LiveGuide to open on the guide. Recordings are the Recordings area's own place.
    /// </summary>
    public sealed partial class LiveTvPage : Page
    {
        const string ChannelsKey = "channels";
        const string GuideKey = "guide";

        string tab = ChannelsKey;
        bool opened;

        public LiveTvPage()
        {
            InitializeComponent();
            NavigationCacheMode = NavigationCacheMode.Enabled;
            TabRow.Children.Add(Chips.Make(ChannelsKey, "Channels", true, OnTab));
            TabRow.Children.Add(Chips.Make(GuideKey, "Guide", false, OnTab));
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            var wanted = (e.Parameter as string) == RouteTable.LiveGuide ? GuideKey : (opened ? tab : ChannelsKey);
            opened = true;
            ChannelsPane.Resume();
            Show(wanted);
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            ChannelsPane.Pause();
        }

        void OnTab(object sender, RoutedEventArgs e) => Show((string)((FrameworkElement)sender).Tag);

        void Show(string which)
        {
            tab = which;
            Chips.Select(TabRow, which);
            var guide = which == GuideKey;
            ChannelsPane.Visibility = guide ? Visibility.Collapsed : Visibility.Visible;
            GuidePane.Visibility = guide ? Visibility.Visible : Visibility.Collapsed;
            if (guide) GuidePane.Start(AppSession.Api); else ChannelsPane.Start(AppSession.Api);
        }
    }
}
