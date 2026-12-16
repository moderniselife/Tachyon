using System.Collections.Generic;

namespace Tachyon.Core
{
    // Collections and playlists of films and shows (Android's Models2.kt). Mirrors docs/api.md.

    public sealed class CollectionSummary
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public string Description { get; set; }
        /// <summary>smart | manual | tmdb</summary>
        public string Kind { get; set; } = "manual";
        public bool Pinned { get; set; }
        public int Count { get; set; }
        /// <summary>Up to four posters for the mosaic.</summary>
        public List<Art> Art { get; set; } = new List<Art>();
    }

    public sealed class VideoPlaylistSummary
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public string Description { get; set; }
        public int Count { get; set; }
        public long DurationMs { get; set; }
        public List<Art> Art { get; set; } = new List<Art>();
    }

    public sealed class VideoPlaylistEntry
    {
        public string ItemId { get; set; } = "";
        public TitleCard Title { get; set; } = new TitleCard();
    }

    public sealed class VideoPlaylistDetail
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public string Description { get; set; }
        public int Count { get; set; }
        public long DurationMs { get; set; }
        public List<Art> Art { get; set; } = new List<Art>();
        public List<VideoPlaylistEntry> Items { get; set; } = new List<VideoPlaylistEntry>();
    }
}
