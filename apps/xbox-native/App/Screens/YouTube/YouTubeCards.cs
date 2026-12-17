using Tachyon.XboxNative.Player;
using System;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Home;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.YouTubeScreens
{
    /// <summary>The small pieces the YouTube screens share.</summary>
    internal static class YouTubeCards
    {
        /// <summary>A video as a 16:9 card (YouTubeCard in Android's ui/YouTube.kt). The length (or LIVE) leads the line under the title.</summary>
        public static LandscapeCard Card(YouTubeItem item)
        {
            var s = AppSession.Store.Current;
            var badge = YouTubeFormat.Badge(item);
            var meta = item.Meta;
            var card = new LandscapeCard
            {
                Title = item.Title ?? "",
                Meta = string.IsNullOrEmpty(badge) ? meta : (string.IsNullOrEmpty(meta) ? badge : badge + " · " + meta),
                // straight from YouTube's image server unless the server gave a picture of its own: the token only goes to the person's own server
                ImageUrl = Urls.Media(s.ServerUrl, item.Thumb, s.Token),
                Progress = item.Progress,
            };
            var id = item.Id;
            card.Click += (a, b) => Play(id);
            return card;
        }

        public static void Play(string videoId)
        {
            if (!string.IsNullOrEmpty(videoId)) ShellPage.Current.Go(RouteTable.Player, PlayerArgs.ForYouTube(videoId));
        }

        public static SectionRow Row(string title, System.Collections.Generic.IList<YouTubeItem> items, int limit)
        {
            var section = new SectionRow { Title = title };
            var stack = HomeBlocks.RowStack();
            for (var i = 0; i < items.Count && i < limit; i++) stack.Children.Add(Card(items[i]));
            section.Content = HomeBlocks.Scroller(stack);
            return section;
        }

        /// <summary>Cards that wrap onto as many lines as it takes.</summary>
        public static FlowPanel Flow(System.Collections.Generic.IList<YouTubeItem> items)
        {
            var flow = new FlowPanel { HorizontalGap = 24, VerticalGap = 40, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            foreach (var item in items) flow.Children.Add(Card(item));
            return flow;
        }
    }
}
