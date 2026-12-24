using System;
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
    /// Live TV, laid out as on the web: "Live TV" with a line of counts, the tabs Networks, Guide and Channels (and Recordings, which is the
    /// Recordings area's own place), and a search box. Networks is the front page: an "on now" billboard, the networks and a row of channels
    /// for each. Typing in the search lists the matching channels from every network. Playing a channel opens the player route with the
    /// channel's id; leaving the player returns here, to the same place. The parameter is RouteTable.LiveGuide to open on the guide.
    /// </summary>
    public sealed partial class LiveTvPage : Page
    {
        const string NetworksKey = "networks";
        const string GuideKey = "guide";
        const string ChannelsKey = "channels";
        const string RecordingsKey = "recordings";

        readonly DispatcherTimer typing = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(300) };
        string tab = NetworksKey;
        bool opened;

        public LiveTvPage()
        {
            InitializeComponent();
            NavigationCacheMode = NavigationCacheMode.Enabled;
            TabRow.Children.Add(Chips.Make(NetworksKey, "Networks", true, OnTab));
            TabRow.Children.Add(Chips.Make(GuideKey, "Guide", false, OnTab));
            TabRow.Children.Add(Chips.Make(ChannelsKey, "Channels", false, OnTab));
            TabRow.Children.Add(Chips.Make(RecordingsKey, "Recordings", false, OnTab));
            typing.Tick += (s, e) => { typing.Stop(); Show(tab); };
            NetworksPane.SummaryChanged += (s, e) => UpdateSubtitle();
            ChannelsPane.SummaryChanged += (s, e) => UpdateSubtitle();
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            var wanted = (e.Parameter as string) == RouteTable.LiveGuide ? GuideKey : (opened ? tab : NetworksKey);
            opened = true;
            NetworksPane.Resume();
            ChannelsPane.Resume();
            Show(wanted);
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            NetworksPane.Pause();
            ChannelsPane.Pause();
            typing.Stop();
        }

        void OnTab(object sender, RoutedEventArgs e)
        {
            var key = (string)((FrameworkElement)sender).Tag;
            if (key == RecordingsKey)
            {
                // a place of its own; the lit chip stays on the tab we are on
                Chips.Select(TabRow, tab);
                ShellPage.Current.Go(RouteTable.Recordings);
                return;
            }
            Show(key);
        }

        void OnTextChanged(object sender, TextChangedEventArgs e)
        {
            typing.Stop();
            typing.Start();
        }

        void Show(string which)
        {
            tab = which;
            Chips.Select(TabRow, which);
            var query = Box.Text.Trim();
            // searching from the front page lists the matching channels of every network
            var channels = which == ChannelsKey || (which == NetworksKey && query.Length > 0);
            var guide = which == GuideKey;
            NetworksPane.Visibility = which == NetworksKey && !channels ? Visibility.Visible : Visibility.Collapsed;
            ChannelsPane.Visibility = channels ? Visibility.Visible : Visibility.Collapsed;
            GuidePane.Visibility = guide ? Visibility.Visible : Visibility.Collapsed;
            Box.Visibility = guide ? Visibility.Collapsed : Visibility.Visible;
            if (guide) GuidePane.Start(AppSession.Api);
            else if (channels) { ChannelsPane.Start(AppSession.Api); ChannelsPane.SetQuery(query); }
            else NetworksPane.Start(AppSession.Api);
            UpdateSubtitle();
        }

        void UpdateSubtitle()
        {
            string text;
            if (tab == GuideKey) text = "What is on, six hours at a time";
            else if (ChannelsPane.Visibility == Visibility.Visible) text = ChannelsPane.Summary;
            else text = NetworksPane.Summary;
            Subtitle.Text = text ?? "";
            Subtitle.Visibility = string.IsNullOrEmpty(Subtitle.Text) ? Visibility.Collapsed : Visibility.Visible;
        }
    }
}
