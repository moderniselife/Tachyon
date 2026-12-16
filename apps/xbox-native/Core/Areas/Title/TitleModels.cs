using System.Collections.Generic;

namespace Tachyon.Core
{
    // Models for the title pages (Android's Models2/Models4/ModelsTmdb.kt). TitleDetail, TitleCard, TitleFacts and
    // ExternalRatings are in Core/Models already; these are the rest. Unknown fields are ignored, missing ones default.

    /// <summary>GET /marks: this profile's watchlist, hearts and 1-10 ratings.</summary>
    public sealed class TitleMarks
    {
        public List<string> Watchlist { get; set; } = new List<string>();
        public List<string> Favorites { get; set; } = new List<string>();
        public Dictionary<string, int> Ratings { get; set; } = new Dictionary<string, int>();
    }

    public sealed class TitlePlaylist
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public int Count { get; set; }
    }

    /// <summary>A problem to pick when reporting ("Wrong audio language"), from the server's list.</summary>
    public sealed class TitleIssueProblem
    {
        public string Key { get; set; } = "";
        /// <summary>video | audio | subtitle | other</summary>
        public string Kind { get; set; } = "other";
        public string Label { get; set; } = "";

        /// <summary>The heading it is listed under.</summary>
        public string Heading
        {
            get
            {
                switch (Kind)
                {
                    case "video": return "Video";
                    case "audio": return "Audio";
                    case "subtitle": return "Subtitles";
                    default: return "Something else";
                }
            }
        }
    }

    sealed class TitleIssueProblemList { public List<TitleIssueProblem> Items { get; set; } = new List<TitleIssueProblem>(); }

    public sealed class TitleWrongLanguageRequest
    {
        public bool Made { get; set; }
        public string Status { get; set; }
        public string Why { get; set; }
    }

    /// <summary>What marking the wrong language did.</summary>
    public sealed class TitleWrongLanguageResult
    {
        public int Marked { get; set; }
        public bool Hidden { get; set; }
        public TitleWrongLanguageRequest Request { get; set; }

        public string Summary(string label)
        {
            var s = Marked == 0
                ? "Nothing in " + label + " was available to mark."
                : "Marked " + label + " as the wrong language" + (Hidden ? " and hid it" : "") + ".";
            if (Request != null)
            {
                if (Request.Made)
                    s += Request.Status == "pending" ? " The English version was requested and is waiting for approval." : " The English version was requested.";
                else s += " " + (Request.Why ?? "It could not be requested.");
            }
            return s;
        }
    }

    sealed class TitleTrailerKey { public string Key { get; set; } }

    /// <summary>GET /requests/status</summary>
    public sealed class TitleRequestsStatus
    {
        public bool Enabled { get; set; }
        public bool CanRequest { get; set; }
        public bool Music { get; set; }
        public bool Books { get; set; }
    }

    /// <summary>One episode, as a request names it.</summary>
    public sealed class TitleEpisodeRef
    {
        public int Season { get; set; }
        public int Episode { get; set; }

        public override bool Equals(object obj) => obj is TitleEpisodeRef o && o.Season == Season && o.Episode == Episode;
        public override int GetHashCode() => Season * 10007 + Episode;
        public TitleEpisodeRef() { }
        public TitleEpisodeRef(int season, int episode) { Season = season; Episode = episode; }
    }

    public sealed class TitleMissingEpisode
    {
        public int Episode { get; set; }
        public string Name { get; set; }
        public string AirDate { get; set; }
        public string Still { get; set; }
    }

    public sealed class TitleMissingSeason
    {
        public int Number { get; set; }
        public string Name { get; set; }
        public string AirDate { get; set; }
        public int EpisodeCount { get; set; }
        public int HaveCount { get; set; }
        public bool WholeSeasonMissing { get; set; }
        /// <summary>The aired episodes the library doesn't have.</summary>
        public List<TitleMissingEpisode> Missing { get; set; } = new List<TitleMissingEpisode>();
    }

    public sealed class TitleUpcomingSeason
    {
        public int Number { get; set; }
        public string Name { get; set; }
        public string AirDate { get; set; }
        public bool Announced { get; set; }
    }

    public sealed class TitleRequestedParts
    {
        public bool All { get; set; }
        public List<int> Seasons { get; set; } = new List<int>();
        public List<TitleEpisodeRef> Episodes { get; set; } = new List<TitleEpisodeRef>();
    }

    /// <summary>GET /titles/{id}/missing (and /requests/shows/{tmdb}/seasons): seasons the library doesn't have, aired or not out yet.</summary>
    public sealed class TitleMissingReport
    {
        public long TmdbId { get; set; }
        public List<TitleMissingSeason> Seasons { get; set; } = new List<TitleMissingSeason>();
        public List<TitleUpcomingSeason> UpcomingSeasons { get; set; } = new List<TitleUpcomingSeason>();
        public TitleRequestedParts Requested { get; set; } = new TitleRequestedParts();

        public bool IsRequested(int season) => Requested.All || Requested.Seasons.Contains(season);

        public bool IsEpisodeRequested(int season, int episode) =>
            IsRequested(season) || Requested.Episodes.Contains(new TitleEpisodeRef(season, episode));
    }

    public sealed class TitleCreatedRequest
    {
        public string Id { get; set; } = "";
        public string Title { get; set; } = "";
        public string Status { get; set; } = "";
    }

    /// <summary>One open request for a title (GET /requests/for/{movie|tv}/{id}).</summary>
    public sealed class TitleOpenRequest
    {
        public string Id { get; set; } = "";
        public string Status { get; set; } = "pending";
        public bool Mine { get; set; }
        /// <summary>Null with no episodes: the whole show (or the film).</summary>
        public List<int> Seasons { get; set; }
        public List<TitleEpisodeRef> Episodes { get; set; }

        public bool WholeTitle => Seasons == null && (Episodes == null || Episodes.Count == 0);
    }

    public sealed class TitleOpenRequests
    {
        public List<TitleOpenRequest> Items { get; set; } = new List<TitleOpenRequest>();
        public bool CanManage { get; set; }
    }

    sealed class TitleWantedList { public List<TitleWantedItem> Items { get; set; } = new List<TitleWantedItem>(); }

    public sealed class TitleWantedItem
    {
        public string MediaType { get; set; } = "movie";
        public long TmdbId { get; set; }
        public string Title { get; set; } = "";
        public int? Year { get; set; }
        public string Poster { get; set; }
    }

    // ---- a title the library doesn't have, as TMDB knows it: GET /tmdb/{movie|tv}/{id} ----
    // Image addresses here are absolute (TMDB's own), unlike the library's /api/v1/art paths.

    public sealed class TmdbPerson
    {
        public string PersonId { get; set; }
        public string Name { get; set; } = "";
        public string Photo { get; set; }
        public string Character { get; set; }
        public string Job { get; set; }

        /// <summary>The part, else the job (the line under the name).</summary>
        public string Sub => !string.IsNullOrWhiteSpace(Character) ? Character : (!string.IsNullOrWhiteSpace(Job) ? Job : null);
    }

    public sealed class TmdbTrailer
    {
        public string Key { get; set; } = "";
        public string Name { get; set; }
        public string Type { get; set; }
    }

    public sealed class TmdbSeason
    {
        public int Number { get; set; }
        public string Name { get; set; }
        public string Overview { get; set; }
        public string AirDate { get; set; }
        public int EpisodeCount { get; set; }
        public string Poster { get; set; }
    }

    public sealed class TmdbMore
    {
        public string MediaType { get; set; } = "movie";
        public long TmdbId { get; set; }
        public string Title { get; set; } = "";
        public int? Year { get; set; }
        public string Poster { get; set; }
        /// <summary>Set when the library has it.</summary>
        public string TitleId { get; set; }
    }

    public sealed class TmdbRatings { public double? Tmdb { get; set; } }

    public sealed class TmdbTitle
    {
        public string MediaType { get; set; } = "movie";
        public long TmdbId { get; set; }
        /// <summary>Set when the library has it after all (and this account can open it).</summary>
        public string TitleId { get; set; }
        public string Title { get; set; } = "";
        public string OriginalTitle { get; set; }
        public int? Year { get; set; }
        public string Overview { get; set; }
        public List<string> Genres { get; set; } = new List<string>();
        public long? RuntimeMs { get; set; }
        public string FirstAired { get; set; }
        public string LastAired { get; set; }
        public int? SeasonCount { get; set; }
        public int? EpisodeCount { get; set; }
        public double? Rating { get; set; }
        public TmdbRatings Ratings { get; set; }
        public Dictionary<string, string> Certifications { get; set; } = new Dictionary<string, string>();
        public List<string> Keywords { get; set; } = new List<string>();
        public string Poster { get; set; }
        public string Backdrop { get; set; }
        public string Logo { get; set; }
        public List<TmdbPerson> Cast { get; set; } = new List<TmdbPerson>();
        public List<TmdbPerson> Crew { get; set; } = new List<TmdbPerson>();
        public List<TmdbTrailer> Trailers { get; set; } = new List<TmdbTrailer>();
        public TitleFacts Facts { get; set; } = new TitleFacts();
        public List<TmdbSeason> Seasons { get; set; } = new List<TmdbSeason>();
        public List<TmdbMore> MoreLikeThis { get; set; } = new List<TmdbMore>();

        public bool IsShow => MediaType == "tv";
    }
}
