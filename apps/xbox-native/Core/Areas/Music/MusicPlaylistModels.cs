using System.Collections.Generic;

namespace Tachyon.Core
{
    // The profile's music playlists (web/src/api/types.ts MusicPlaylistCard, MusicPlaylistDetail; docs/api.md "Music playlists").

    public sealed class MusicPlaylistCard
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public string Description { get; set; }
        public int TrackCount { get; set; }
        public long DurationMs { get; set; }
        /// <summary>Album cover paths, up to four.</summary>
        public List<string> Covers { get; set; } = new List<string>();
    }

    public sealed class MusicPlaylistList
    {
        public List<MusicPlaylistCard> Items { get; set; } = new List<MusicPlaylistCard>();
    }

    /// <summary>One entry of a playlist: a track, and the entry's own id (a track may appear twice).</summary>
    public sealed class MusicPlaylistItem
    {
        public string ItemId { get; set; } = "";
        public string Id { get; set; } = "";
        public string Title { get; set; } = "";
        public string Artist { get; set; } = "";
        public string Album { get; set; } = "";
        public string AlbumId { get; set; }
        public long? DurationMs { get; set; }
        public string Art { get; set; }
    }

    public sealed class MusicPlaylistDetail
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public string Description { get; set; }
        public int TrackCount { get; set; }
        public long DurationMs { get; set; }
        public List<string> Covers { get; set; } = new List<string>();
        public List<MusicPlaylistItem> Items { get; set; } = new List<MusicPlaylistItem>();
        /// <summary>Set when the playlist came from an import.</summary>
        public string ImportId { get; set; }
        /// <summary>Songs still to arrive: they join the playlist by themselves.</summary>
        public int Waiting { get; set; }
    }
}
