using System.Collections.Generic;
using Newtonsoft.Json;

namespace Tachyon.Core
{
    // Live TV as the server sends it (crates/api/src/livetv.rs; Android's Models2.kt). Unknown fields are ignored and
    // missing ones keep these defaults, so older and newer servers both decode. Times are ISO 8601 text.

    public sealed class Programme
    {
        public string Id { get; set; } = "";
        public string ChannelId { get; set; } = "";
        public string Start { get; set; } = "";
        public string Stop { get; set; } = "";
        public string Title { get; set; } = "";
        public string Subtitle { get; set; }
        public string Description { get; set; }
        public string EpisodeNum { get; set; }
        public List<string> Categories { get; set; } = new List<string>();
        public string Icon { get; set; }
        public bool IsNew { get; set; }
        public bool IsPremiere { get; set; }
        public string RecordingId { get; set; }
        public string RecordingState { get; set; }
    }

    /// <summary>How reliably a channel starts, from people playing it and the server's own checks.</summary>
    public sealed class ChannelHealth
    {
        public double Score { get; set; }
        public int Samples { get; set; }
        public string Label { get; set; } = "";

        /// <summary>"Reliable, 95% of starts".</summary>
        [JsonIgnore] public string Text => Label + ", " + (int)System.Math.Round(Score * 100) + "% of starts";
        /// <summary>Where the dot sits on the red to green bar, 0 to 1 (10% or below is red, above 90% green).</summary>
        [JsonIgnore] public double Position => System.Math.Max(0, System.Math.Min(1, (Score - 0.1) / 0.8));
    }

    public sealed class Channel
    {
        public string Id { get; set; } = "";
        public string TunerId { get; set; } = "";
        public string TunerName { get; set; } = "";
        public string Number { get; set; } = "";
        public string Name { get; set; } = "";
        public string Logo { get; set; }
        public bool Hd { get; set; }
        public string GroupTitle { get; set; }
        public bool Enabled { get; set; } = true;
        public bool Favourite { get; set; }
        public Programme Now { get; set; }
        public Programme Next { get; set; }
        /// <summary>Where this feed is for ("Brazil"), when its playlist says.</summary>
        public string Region { get; set; }
        public ChannelHealth Health { get; set; }
        /// <summary>The network it belongs to (Seven, Pluto TV, IPTV.org); its colour tints the channel's card.</summary>
        public ChannelNetwork Network { get; set; }
        /// <summary>What its playlist group says it is ("News", "Kids").</summary>
        public List<string> Categories { get; set; } = new List<string>();
    }

    public sealed class ChannelNetwork
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        /// <summary>"#rrggbb"; null means the viewer's accent colour.</summary>
        public string Colour { get; set; }
    }

    public sealed class ChannelList
    {
        public List<Channel> Items { get; set; } = new List<Channel>();
        public int? Total { get; set; }
        public int? Offset { get; set; }
    }

    /// <summary>A network of channels (Seven, Pluto TV, IPTV.org) as the server groups them.</summary>
    public sealed class LiveNetwork
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public int ChannelCount { get; set; }
        public int OnNowCount { get; set; }
        /// <summary>"#rrggbb"; null means the viewer's accent colour.</summary>
        public string Colour { get; set; }
        /// <summary>The lead channel's logo; use it with <see cref="LogoChannelId"/>.</summary>
        public string Logo { get; set; }
        public string LogoChannelId { get; set; }
        /// <summary>A shelf's worth of its channels (on now with a picture first), when the list was asked for with a preview.</summary>
        public List<Channel> Preview { get; set; } = new List<Channel>();
    }

    public sealed class LiveCategoryCount
    {
        public string Name { get; set; } = "";
        public int Count { get; set; }
    }

    /// <summary>GET /livetv/networks/{id}: one network and a page of its channels with what is on now and next.</summary>
    public sealed class LiveNetworkDetail
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public string Colour { get; set; }
        public string Logo { get; set; }
        public string LogoChannelId { get; set; }
        public int ChannelCount { get; set; }
        public int OnNowCount { get; set; }
        public List<Channel> Channels { get; set; } = new List<Channel>();
        /// <summary>How many channels match the filter (more pages than came when bigger).</summary>
        public int? Total { get; set; }
        public List<LiveCategoryCount> Categories { get; set; } = new List<LiveCategoryCount>();
    }

    /// <summary>What the Networks page features on its billboard: a channel and the programme it is airing now.</summary>
    public sealed class LiveFeatured
    {
        public Channel Channel { get; set; }
        public Programme Programme { get; set; }
    }

    public sealed class LiveNetworkList
    {
        public List<LiveNetwork> Items { get; set; } = new List<LiveNetwork>();
    }

    public sealed class LiveStatus
    {
        public bool Enabled { get; set; }
        public bool CanPlay { get; set; }
        public bool CanRecord { get; set; }
    }

    public sealed class GuideChannel
    {
        public string ChannelId { get; set; } = "";
        public List<Programme> Programmes { get; set; } = new List<Programme>();
    }

    public sealed class Guide
    {
        public string Start { get; set; } = "";
        public string End { get; set; } = "";
        public List<GuideChannel> Channels { get; set; } = new List<GuideChannel>();
    }

    /// <summary>What POST /livetv/channels/{id}/play answers. <see cref="ToSession"/> makes the player's own session of it.</summary>
    public sealed class LivePlayAnswer
    {
        public string Id { get; set; } = "";
        public Channel Channel { get; set; } = new Channel();
        public Programme Now { get; set; }
        public Programme Next { get; set; }
        public string Url { get; set; } = "";
        public string HlsUrl { get; set; } = "";
        public string Mime { get; set; } = "application/vnd.apple.mpegurl";
        public string Method { get; set; } = "remux";
        public List<string> Reasons { get; set; } = new List<string>();
    }
}
