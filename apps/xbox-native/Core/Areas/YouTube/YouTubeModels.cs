using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Tachyon.Core
{
    /// <summary>Whether YouTube works here and for this profile (YouTubeStatus in Android's data/YouTube.kt).</summary>
    public sealed class YouTubeStatus
    {
        public bool Enabled { get; set; }
        public bool Available { get; set; }
        public bool Restricted { get; set; }
        public bool SignedIn { get; set; }
        /// <summary>profile, server or null.</summary>
        public string Account { get; set; }
        public bool NeedsSignIn { get; set; }
        public bool MarkWatched { get; set; }
        public string Error { get; set; }

        /// <summary>Shown in the navigation: on for this server and this profile.</summary>
        public bool Visible => Enabled && !Restricted;
    }

    public sealed class YouTubeItem
    {
        public string Id { get; set; } = "";
        public string Title { get; set; } = "";
        public string Channel { get; set; }
        public string ChannelId { get; set; }
        public double? Duration { get; set; }
        public string Thumbnail { get; set; } = "";
        public long? ViewCount { get; set; }
        public long? Timestamp { get; set; }
        public bool Live { get; set; }
        public double? PositionS { get; set; }
        public bool Finished { get; set; }

        /// <summary>How much has been watched, 0 to 1.</summary>
        public double Progress
        {
            get
            {
                if (Finished) return 1.0;
                if (PositionS.HasValue && Duration.HasValue && Duration.Value > 0) return Math.Min(1.0, Math.Max(0.0, PositionS.Value / Duration.Value));
                return 0.0;
            }
        }

        /// <summary>The picture: the server's thumbnail, else YouTube's own for the video.</summary>
        public string Thumb => string.IsNullOrWhiteSpace(Thumbnail) ? "https://i.ytimg.com/vi/" + Id + "/mqdefault.jpg" : Thumbnail;

        /// <summary>"Channel · 1.2M views · 3 days ago".</summary>
        public string Meta => YouTubeFormat.Meta(this, DateTimeOffset.UtcNow.ToUnixTimeMilliseconds());
    }

    public sealed class YouTubeSection
    {
        public List<YouTubeItem> Items { get; set; } = new List<YouTubeItem>();
        public string Error { get; set; }
        public string Code { get; set; }
    }

    public sealed class YouTubeHome
    {
        public List<YouTubeItem> Continue { get; set; } = new List<YouTubeItem>();
        public YouTubeSection Subscriptions { get; set; } = new YouTubeSection();
        public YouTubeSection Recommended { get; set; } = new YouTubeSection();
        public string Account { get; set; }
    }

    public sealed class YouTubeList
    {
        public List<YouTubeItem> Items { get; set; } = new List<YouTubeItem>();
    }

    public sealed class YouTubeChannel
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public string Avatar { get; set; }
        public string Banner { get; set; }
        public long? Subscribers { get; set; }
    }

    public sealed class YouTubeChannelPage
    {
        public YouTubeChannel Channel { get; set; }
        public string Title { get; set; }
        public List<YouTubeItem> Items { get; set; } = new List<YouTubeItem>();
    }

    public sealed class YouTubeVideo
    {
        public string Id { get; set; } = "";
        public string Title { get; set; } = "";
        public string Channel { get; set; }
        public string ChannelId { get; set; }
        public double? Duration { get; set; }
        public string Description { get; set; }
        public long? ViewCount { get; set; }
        public string UploadDate { get; set; }
        public bool Live { get; set; }
    }

    /// <summary>What POST /youtube/videos/{id}/play answers: the stream's address (HLS) and the video.</summary>
    public sealed class YouTubePlay
    {
        public string Id { get; set; } = "";
        public string HlsUrl { get; set; } = "";
        public bool Live { get; set; }
        public long StartMs { get; set; }
        public long? DurationMs { get; set; }
        public YouTubeVideo Video { get; set; } = new YouTubeVideo();
    }

    /// <summary>A feed the signed-in account has: its route and its chip.</summary>
    public sealed class YouTubeFeed
    {
        YouTubeFeed(string path, string label) { Path = path; Label = label; }
        public string Path { get; }
        public string Label { get; }

        public static readonly YouTubeFeed Subscriptions = new YouTubeFeed("subscriptions", "Subscriptions");
        public static readonly YouTubeFeed WatchLater = new YouTubeFeed("watch-later", "Watch later");
        public static readonly YouTubeFeed Liked = new YouTubeFeed("liked", "Liked");
        public static readonly YouTubeFeed History = new YouTubeFeed("history", "History");
        public static readonly IReadOnlyList<YouTubeFeed> All = new[] { Subscriptions, WatchLater, Liked, History };
    }

    /// <summary>Words for lengths, views and ages (YouTubeFormat in Android's data/YouTube.kt).</summary>
    public static class YouTubeFormat
    {
        /// <summary>"3:07" or "1:02:03"; null when there is no length.</summary>
        public static string Duration(double? seconds)
        {
            if (!seconds.HasValue || seconds.Value <= 0) return null;
            var t = (int)Math.Round(seconds.Value, MidpointRounding.AwayFromZero);
            var h = t / 3600;
            var m = (t % 3600) / 60;
            var s = t % 60;
            return h > 0
                ? string.Format(CultureInfo.InvariantCulture, "{0}:{1:00}:{2:00}", h, m, s)
                : string.Format(CultureInfo.InvariantCulture, "{0}:{1:00}", m, s);
        }

        /// <summary>"950 views", "1.2K views", "34M views"; null when unknown.</summary>
        public static string Views(long? n)
        {
            if (!n.HasValue) return null;
            var v = n.Value;
            if (v >= 1000000000) return Short(v / 1e9, "B");
            if (v >= 1000000) return Short(v / 1e6, "M");
            if (v >= 1000) return Short(v / 1e3, "K");
            if (v == 1) return "1 view";
            return v.ToString(CultureInfo.InvariantCulture) + " views";
        }

        static string Short(double v, string unit) =>
            v >= 10 ? ((long)v).ToString(CultureInfo.InvariantCulture) + unit + " views" : v.ToString("0.0", CultureInfo.InvariantCulture) + unit + " views";

        /// <summary>"5 minutes ago", "3 days ago", "2 years ago" for a unix time in seconds; null when unknown.</summary>
        public static string Ago(long? timestampSeconds, long nowMs)
        {
            if (!timestampSeconds.HasValue) return null;
            var d = Math.Max(0L, nowMs / 1000 - timestampSeconds.Value);
            if (d < 3600) return Unit(Math.Max(1, d / 60), "minute");
            if (d < 86400) return Unit(d / 3600, "hour");
            if (d < 86400L * 30) return Unit(d / 86400, "day");
            if (d < 86400L * 365) return Unit(d / (86400L * 30), "month");
            return Unit(d / (86400L * 365), "year");
        }

        static string Unit(long n, string word) => n.ToString(CultureInfo.InvariantCulture) + " " + word + (n == 1 ? "" : "s") + " ago";

        /// <summary>The line under a card's title.</summary>
        public static string Meta(YouTubeItem item, long nowMs) =>
            string.Join(" · ", new[] { item.Channel, Views(item.ViewCount), Ago(item.Timestamp, nowMs) }.Where(s => !string.IsNullOrWhiteSpace(s)));

        /// <summary>The badge on a card's corner: LIVE or the length.</summary>
        public static string Badge(YouTubeItem item) => item.Live ? "LIVE" : Duration(item.Duration);
    }
}
