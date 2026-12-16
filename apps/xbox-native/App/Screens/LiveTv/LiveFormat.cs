using System;
using System.Globalization;
using Tachyon.Core;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Tachyon.XboxNative.Player;

namespace Tachyon.XboxNative.LiveScreens
{
    /// <summary>Words and times for Live TV, in the viewer's own clock.</summary>
    internal static class LiveFormat
    {
        public static string Clock(long ms) =>
            DateTimeOffset.FromUnixTimeMilliseconds(ms).ToLocalTime().ToString("t", CultureInfo.CurrentCulture);

        public static string DayClock(long ms) =>
            DateTimeOffset.FromUnixTimeMilliseconds(ms).ToLocalTime().ToString("ddd d MMM, t", CultureInfo.CurrentCulture);

        /// <summary>"9:00 AM - 10:00 AM" (what is known of it).</summary>
        public static string Span(Programme p)
        {
            var s = LiveTime.Parse(p.Start);
            var e = LiveTime.Parse(p.Stop);
            if (s.HasValue && e.HasValue) return Clock(s.Value) + " - " + Clock(e.Value);
            return s.HasValue ? Clock(s.Value) : "";
        }

        /// <summary>A channel's logo address with the sign-in token (null when it has none).</summary>
        public static string Logo(Channel c)
        {
            var s = AppSession.Store.Current;
            return Urls.Media(s.ServerUrl, c.Logo, s.Token, 160);
        }

        /// <summary>Tunes in: the player route opens the channel and gives the tuner back when it is left.</summary>
        public static void Watch(string channelId)
        {
            if (!string.IsNullOrEmpty(channelId)) ShellPage.Current.Go(RouteTable.Player, new PlayerArgs { ChannelId = channelId });
        }
    }
}
