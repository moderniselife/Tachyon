using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Tachyon.Core
{
    /// <summary>Words and rules for music and book requests (MusicLogic and BookLogic in Android's MusicRequests.kt).</summary>
    public static class RqLogic
    {
        public static string StatusLabel(string s)
        {
            switch (s)
            {
                case "pending": return "Waiting for approval";
                case "approved": return "Approved";
                case "searching": return "Looking for it";
                case "sent": return "Downloading";
                case "available": return "In your library";
                case "declined": return "Declined";
                case "failed": return "Couldn't find it";
                default: return s ?? "";
            }
        }

        /// <summary>"Band · 2019 · Album"</summary>
        public static string AlbumMeta(RqMusicAlbum a)
        {
            var kind = a.Type == "EP" ? "EP" : a.Studio ? "Album" : (string.IsNullOrWhiteSpace(a.Type) ? null : a.Type);
            return Join(NullIfBlank(a.Artist), a.Year?.ToString(CultureInfo.InvariantCulture), kind);
        }

        /// <summary>"Artist · Group · GB"</summary>
        public static string ArtistMeta(RqMusicArtist a) => Join("Artist", a.Disambiguation, a.Country);

        /// <summary>Your own list: albums and artists, but not the albums an artist request brought along.</summary>
        public static List<RqMusicRequest> Own(IEnumerable<RqMusicRequest> all) =>
            all.Where(r => r.ParentId == null || r.Kind == "album").ToList();

        /// <summary>The line under a music request: what it covers, the year and (for a manager) who asked.</summary>
        public static string RequestMeta(RqMusicRequest r, bool manage)
        {
            var what = r.Kind == "artist" ? (r.Watch ? "Artist, and new albums" : "Artist, every studio album") : r.Artist;
            return Join(NullIfBlank(what), r.Year?.ToString(CultureInfo.InvariantCulture), manage ? NullIfBlank(r.UserName) : null);
        }

        public static string BookKindLabel(string kind) => kind == "audiobook" ? "Audiobook" : "E-book";

        public static string BookMeta(string author, int? year) => Join(NullIfBlank(author), year?.ToString(CultureInfo.InvariantCulture));

        public static string BookRequestMeta(RqBookRequest r, bool manage) =>
            Join(BookKindLabel(r.Kind), NullIfBlank(r.Author), r.Year?.ToString(CultureInfo.InvariantCulture), manage ? NullIfBlank(r.UserName) : null);

        /// <summary>"3:07"</summary>
        public static string Duration(int seconds) => (seconds / 60).ToString(CultureInfo.InvariantCulture) + ":" + (seconds % 60).ToString("00", CultureInfo.InvariantCulture);

        /// <summary>"Discovery · 5:20" (the album only where asked for).</summary>
        public static string SongMeta(RqMusicSong s, bool withAlbum) =>
            Join(withAlbum ? NullIfBlank(s.Album) : null, s.Seconds == null ? null : Duration(s.Seconds.Value));

        /// <summary>The tone of the dot beside a music or book request's status.</summary>
        public static string Tone(string status)
        {
            switch (status)
            {
                case "available": return "ready";
                case "pending": return "wait";
                case "declined":
                case "failed": return "muted";
                default: return "accent";
            }
        }

        static string NullIfBlank(string s) => string.IsNullOrWhiteSpace(s) ? null : s;

        static string Join(params string[] parts) => string.Join(" · ", parts.Where(p => !string.IsNullOrEmpty(p)));
    }

    /// <summary>Route names for the artist and album pages music is requested from.</summary>
    public static class RequestRoutes
    {
        /// <summary>An artist's page for music the server doesn't have; the parameter is the MusicBrainz id.</summary>
        public const string MusicArtist = "music-request-artist";
        /// <summary>An album's page for music the server doesn't have; the parameter is the MusicBrainz id.</summary>
        public const string MusicAlbum = "music-request-album";
    }
}
