using System.Collections.Generic;

namespace Tachyon.Core
{
    // Mirrors Models2.kt (ArtistCard, AlbumCard, ArtistDetail, AlbumDetail, TrackDto, QueueItem, MusicQueue...) and MusicRequests.kt (MusicPicks).

    public sealed class ArtistCard
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public int AlbumCount { get; set; }
        public int TrackCount { get; set; }
        public Art Art { get; set; } = new Art();
        public string Meta { get; set; } = "";
    }

    public sealed class AlbumCard
    {
        public string Id { get; set; } = "";
        public string Title { get; set; } = "";
        public string Artist { get; set; } = "";
        public string ArtistId { get; set; }
        public int? Year { get; set; }
        public string Genre { get; set; }
        public bool Compilation { get; set; }
        public int TrackCount { get; set; }
        public long DurationMs { get; set; }
        public Art Art { get; set; } = new Art();
        public string Meta { get; set; } = "";
    }

    public sealed class ArtistDetail
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public int AlbumCount { get; set; }
        public int TrackCount { get; set; }
        public Art Art { get; set; } = new Art();
        public string Meta { get; set; } = "";
        public List<AlbumCard> Albums { get; set; } = new List<AlbumCard>();
    }

    public sealed class MusicTrack
    {
        public string Id { get; set; } = "";
        public string Title { get; set; } = "";
        public string Artist { get; set; } = "";
        public string AlbumArtist { get; set; } = "";
        public string ArtistId { get; set; }
        public string Album { get; set; } = "";
        public string AlbumId { get; set; }
        public int Disc { get; set; } = 1;
        public int? Track { get; set; }
        public long? DurationMs { get; set; }
        public string Codec { get; set; }
    }

    public sealed class AlbumDetail
    {
        public string Id { get; set; } = "";
        public string Title { get; set; } = "";
        public string Artist { get; set; } = "";
        public string ArtistId { get; set; }
        public int? Year { get; set; }
        public string Genre { get; set; }
        public bool Compilation { get; set; }
        public int TrackCount { get; set; }
        public long DurationMs { get; set; }
        public Art Art { get; set; } = new Art();
        public string Meta { get; set; } = "";
        public int Discs { get; set; } = 1;
        public List<MusicTrack> Tracks { get; set; } = new List<MusicTrack>();
    }

    public sealed class ReplayGain
    {
        public double? TrackGain { get; set; }
        public double? TrackPeak { get; set; }
        public double? AlbumGain { get; set; }
        public double? AlbumPeak { get; set; }
    }

    /// <summary>One entry of a music queue: what to show and the address of the audio (the server's, or a transcode).</summary>
    public sealed class QueueItem
    {
        public string Id { get; set; } = "";
        public string Title { get; set; } = "";
        public string Artist { get; set; } = "";
        public string Album { get; set; } = "";
        public string AlbumId { get; set; }
        public string ArtistId { get; set; }
        public long? DurationMs { get; set; }
        /// <summary>The cover's address (a server path).</summary>
        public string Art { get; set; }
        public string Url { get; set; } = "";
        public string Mime { get; set; } = "audio/mpeg";
        public ReplayGain ReplayGain { get; set; }
    }

    public sealed class MusicQueue
    {
        public List<QueueItem> Items { get; set; } = new List<QueueItem>();
        public int Index { get; set; }
    }

    public sealed class MusicProfile
    {
        public List<string> AudioCodecs { get; set; } = new List<string>();
        public int? MaxBitrateKbps { get; set; }
    }

    /// <summary>POST /music/queue: exactly one of album, artist or the track ids.</summary>
    public sealed class MusicQueueRequest
    {
        public string AlbumId { get; set; }
        public string ArtistId { get; set; }
        public List<string> TrackIds { get; set; }
        public string LibraryId { get; set; }
        public bool? Shuffle { get; set; }
        public string StartTrackId { get; set; }
        /// <summary>A music playlist to queue (with Shuffle and StartTrackId).</summary>
        public string PlaylistId { get; set; }
        public int? Limit { get; set; }
        public MusicProfile Profile { get; set; }
    }

    public sealed class PickRow<T>
    {
        public string Id { get; set; } = "";
        public string Title { get; set; } = "";
        public List<T> Items { get; set; } = new List<T>();
    }

    /// <summary>GET /music/discover: the "For you" rows. Request rows and the genre chips belong to the Requests follow-up.</summary>
    public sealed class MusicPicks
    {
        public List<PickRow<AlbumCard>> Rows { get; set; } = new List<PickRow<AlbumCard>>();
    }
}
