using System.Collections.Generic;
using Tachyon.Core.Playback;

namespace Tachyon.Core
{
    /// <summary>
    /// What a title page asks the player to play: the parameter of the player route
    /// (<c>ShellPage.Current.Go(RouteTable.Player, new TitlePlayRequest { ... })</c>). The player area reads it;
    /// every field except <see cref="TitleId"/> is optional (null means "let the server and the saved
    /// preferences decide", exactly what Android's Routes.player(id, file) does).
    /// </summary>
    public sealed class TitlePlayRequest
    {
        /// <summary>The movie or episode to play.</summary>
        public string TitleId { get; set; }

        /// <summary>The file (version) the person picked in the version picker; null plays the server's default.</summary>
        public string FileId { get; set; }

        /// <summary>The server's audio track index, when a choice was made before playing; null keeps the default.</summary>
        public int? AudioIndex { get; set; }

        /// <summary>The server's subtitle track index; null keeps the default.</summary>
        public int? SubtitleIndex { get; set; }

        /// <summary>Where to start, in milliseconds; null resumes where this profile stopped (or starts at the beginning).</summary>
        public long? StartMs { get; set; }

        /// <summary>
        /// Set for "Shuffle": the player creates this queue (POST /queues) and plays its first item;
        /// <see cref="TitleId"/> is then the show's id.
        /// </summary>
        public QueueRequest Queue { get; set; }

        /// <summary>
        /// What goes in the player route's parameter. A plain play (no version, tracks, start or queue chosen) is just the
        /// title id, which the player has always accepted; anything more is this object, whose fields mirror the player's
        /// own PlayerArgs.
        /// </summary>
        public object ToRouteParameter() =>
            FileId == null && AudioIndex == null && SubtitleIndex == null && StartMs == null && Queue == null ? (object)TitleId : this;

        /// <summary>A plain "play this title" request.</summary>
        public static TitlePlayRequest For(string titleId, string fileId = null) =>
            new TitlePlayRequest { TitleId = titleId, FileId = string.IsNullOrEmpty(fileId) ? null : fileId };

        /// <summary>"Shuffle" on a show: every episode in random order (Android: QueueState.request(titleId, shuffle = true)).</summary>
        public static TitlePlayRequest ShuffleOf(string showId) =>
            new TitlePlayRequest { TitleId = showId, Queue = new QueueRequest { TitleId = showId, Shuffle = true } };
    }

    /// <summary>The Title area's routes and how a title that is not in the library is named in a route parameter.</summary>
    public static class TitleRoutes
    {
        /// <summary>
        /// The page for a title the library does not have (TMDB); the parameter is <see cref="TmdbArg"/>. The same route name
        /// and parameter Home and Search already open (SearchRoutes.Tmdb).
        /// </summary>
        public const string Tmdb = "tmdb";

        /// <summary>
        /// Where a trailer plays: the YouTube area registers it (the parameter is the YouTube video key, like
        /// Android's Routes.ytPlay). A route nobody has registered opens the "not ready yet" page.
        /// </summary>
        public const string Trailer = "youtube-play";

        /// <summary>The route parameter for a TMDB page: "movie:603" or "tv:1399".</summary>
        public static string TmdbArg(string mediaType, long tmdbId) =>
            (mediaType == "tv" ? "tv" : "movie") + ":" + tmdbId.ToString(System.Globalization.CultureInfo.InvariantCulture);

        public static bool TryParseTmdbArg(string arg, out string mediaType, out long tmdbId)
        {
            mediaType = null; tmdbId = 0;
            if (string.IsNullOrEmpty(arg)) return false;
            var colon = arg.IndexOf(':');
            if (colon <= 0) return false;
            var media = arg.Substring(0, colon);
            if (media != "movie" && media != "tv") return false;
            if (!long.TryParse(arg.Substring(colon + 1), System.Globalization.NumberStyles.None, System.Globalization.CultureInfo.InvariantCulture, out tmdbId) || tmdbId <= 0) return false;
            mediaType = media;
            return true;
        }
    }
}
