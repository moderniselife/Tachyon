using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Tachyon.Core
{
    /// <summary>The words and small decisions of the music screens (Models2.kt, Logic2.kt AudioQueueLogic, MusicScreens.kt).</summary>
    public static class MusicLogic
    {
        /// <summary>Codecs this console plays directly; sent with the queue so the server only transcodes the rest.</summary>
        public static readonly string[] DirectCodecs = { "mp3", "aac", "flac", "opus", "vorbis", "wav" };

        public static MusicProfile Profile() => new MusicProfile { AudioCodecs = DirectCodecs.ToList() };

        /// <summary>Under an album tile: "Artist · 2019".</summary>
        public static string AlbumLine(AlbumCard a) =>
            string.Join(" · ", new[] { a.Artist, a.Year?.ToString(CultureInfo.InvariantCulture) }.Where(s => !string.IsNullOrWhiteSpace(s)));

        /// <summary>Under an artist tile: the server's line, else "3 albums".</summary>
        public static string ArtistLine(ArtistCard a) =>
            !string.IsNullOrWhiteSpace(a.Meta) ? a.Meta : ListsLogic.Plural(a.AlbumCount, "album", "albums");

        /// <summary>Under the album's name: "2019 · Rock · 12 tracks · 45 min".</summary>
        public static string AlbumMeta(AlbumDetail a) =>
            string.Join(" · ", new[]
            {
                a.Year?.ToString(CultureInfo.InvariantCulture), a.Genre, ListsLogic.Plural(a.TrackCount, "track", "tracks"), ListsLogic.Runtime(a.DurationMs),
            }.Where(s => !string.IsNullOrWhiteSpace(s)));

        public static string ArtistMeta(ArtistDetail a) =>
            ListsLogic.Plural(a.AlbumCount, "album", "albums") + " · " + ListsLogic.Plural(a.TrackCount, "track", "tracks");

        /// <summary>The number in front of a track: "4", or "2.4" on a set of several discs; "-" when the file has none.</summary>
        public static string TrackNumber(MusicTrack t, int discs) =>
            (discs > 1 ? t.Disc.ToString(CultureInfo.InvariantCulture) + "." : "") + (t.Track.HasValue ? t.Track.Value.ToString(CultureInfo.InvariantCulture) : "-");

        /// <summary>Under a track's name when it is by someone other than the album's artist; otherwise null.</summary>
        public static string TrackArtist(MusicTrack t, string albumArtist) =>
            !string.IsNullOrWhiteSpace(t.Artist) && t.Artist != albumArtist ? t.Artist : null;

        /// <summary>Where a queue starts: the asked-for track, else the server's index, else the first.</summary>
        public static int StartIndex(MusicQueue q, string startTrackId = null)
        {
            var count = q?.Items?.Count ?? 0;
            if (count == 0) return 0;
            var byId = startTrackId == null ? -1 : q.Items.FindIndex(i => i.Id == startTrackId);
            return Math.Max(0, Math.Min(byId >= 0 ? byId : q.Index, count - 1));
        }

        /// <summary>What the previous button does: start the track again when more than 3 s in, else go to the one before it.</summary>
        public static int PreviousIndex(long positionMs, int index, out bool restart)
        {
            restart = positionMs > 3000 || index <= 0;
            return restart ? Math.Max(0, index) : index - 1;
        }

        /// <summary>The line under the track in the mini player and Now Playing: the artist, then the album.</summary>
        public static string NowLine(QueueItem i) =>
            string.Join(" · ", new[] { i?.Artist, i?.Album }.Where(s => !string.IsNullOrWhiteSpace(s)));

        /// <summary>How much of the track is played, 0 to 1.</summary>
        public static double Fraction(long positionMs, long durationMs) =>
            durationMs <= 0 ? 0 : Math.Max(0, Math.Min(1, (double)positionMs / durationMs));

        /// <summary>ReplayGain can only turn the volume down: a gain above 0 dB stays at full volume (never below 5%).</summary>
        public static double GainVolume(ReplayGain g)
        {
            var db = g?.TrackGain ?? g?.AlbumGain;
            if (db == null || double.IsNaN(db.Value)) return 1.0;
            return Math.Max(0.05, Math.Min(1.0, Math.Pow(10, db.Value / 20)));
        }

        public const string NoAlbums = "No albums yet. The server tags new music in the background.";
        public const string NoArtists = "No artists yet.";
        public const string NoPicks = "Play some music and picks for you will show up here.";
    }
}
