using System.Collections.Generic;

namespace Tachyon.Core
{
    // Mirrors docs/api.md (client API v1). Unknown fields are ignored; missing or null ones keep these defaults.

    public sealed class Art
    {
        public string Poster { get; set; }
        public string Backdrop { get; set; }
        public string Thumb { get; set; }
        public string Bg { get; set; } = "#1A1E2A";
        public string Ink { get; set; } = "#F2F4F8";
        /// <summary>Where to keep in view when the backdrop is cropped (faces, else the busiest part); null: centre.</summary>
        public FocusPoint BackdropFocus { get; set; }
    }

    /// <summary>A point on a picture, X and Y from 0 (left, top) to 1 (right, bottom).</summary>
    public sealed class FocusPoint
    {
        public double X { get; set; }
        public double Y { get; set; }
    }

    public sealed class GuestStar
    {
        public string Name { get; set; } = "";
        public string Character { get; set; }
    }

    /// <summary>Directors, writers and guest stars of an episode, from TMDB.</summary>
    public sealed class EpisodeCredits
    {
        public List<string> Directors { get; set; } = new List<string>();
        public List<string> Writers { get; set; } = new List<string>();
        public List<GuestStar> GuestStars { get; set; } = new List<GuestStar>();

        public string Line
        {
            get
            {
                var parts = new List<string>();
                if (Directors.Count > 0) parts.Add("Directed by " + string.Join(", ", Directors));
                if (Writers.Count > 0) parts.Add("Written by " + string.Join(", ", Writers));
                if (GuestStars.Count > 0)
                {
                    var names = new List<string>();
                    foreach (var g in GuestStars) { if (names.Count == 4) break; names.Add(g.Name); }
                    parts.Add("Guest starring " + string.Join(", ", names));
                }
                return string.Join(" · ", parts);
            }
        }
    }

    /// <summary>
    /// A title, season or episode card. TitleCard and EpisodeCard share one class: the episode-only fields
    /// are null or default on other kinds. Use <see cref="IsEpisode"/> to tell them apart.
    /// </summary>
    public sealed class TitleCard
    {
        public string Id { get; set; } = "";
        /// <summary>movie | show | season | episode</summary>
        public string Kind { get; set; } = "movie";
        public string Title { get; set; } = "";
        public int? Year { get; set; }
        public string Badge { get; set; }
        public Art Art { get; set; } = new Art();
        public string Meta { get; set; } = "";
        public double? Progress { get; set; }
        public bool Playable { get; set; } = true;
        public int? Number { get; set; }
        // episode fields
        public string ShowId { get; set; }
        public string ShowTitle { get; set; }
        public int? SeasonNumber { get; set; }
        public int? EpisodeNumber { get; set; }
        public int? AbsoluteNumber { get; set; }
        public string Code { get; set; }
        public long? DurationMs { get; set; }
        public long? PositionMs { get; set; }
        public bool Watched { get; set; }
        public bool Ready { get; set; }
        public string Overview { get; set; }
        /// <summary>TMDB's score for an episode, out of 10.</summary>
        public double? Rating { get; set; }
        public EpisodeCredits Credits { get; set; }
        /// <summary>On Discover: why it's there ("Because you liked Severance").</summary>
        public string Reason { get; set; }
        /// <summary>On a play session's next-episode card: why it isn't simply the next number.</summary>
        public string Note { get; set; }

        public bool IsEpisode => Kind == "episode";
    }

    public sealed class Hero
    {
        public string Id { get; set; } = "";
        public string Kind { get; set; } = "movie";
        public string Title { get; set; } = "";
        public int? Year { get; set; }
        public string Badge { get; set; }
        public Art Art { get; set; } = new Art();
        public string Meta { get; set; } = "";
        public double? Progress { get; set; }
        public bool Playable { get; set; } = true;
        public string Overview { get; set; }
        public string Label { get; set; } = "";
        public TitleCard Next { get; set; }
    }

    public sealed class Row
    {
        public string Id { get; set; } = "";
        public string Title { get; set; } = "";
        /// <summary>landscape | poster</summary>
        public string Style { get; set; } = "poster";
        public List<TitleCard> Items { get; set; } = new List<TitleCard>();

        public bool Landscape => Style == "landscape";
    }

    public sealed class RequestSuggestion
    {
        public string MediaType { get; set; } = "movie";
        public long TmdbId { get; set; }
        public string Title { get; set; } = "";
        public int? Year { get; set; }
        public string Poster { get; set; }
        /// <summary>Someone here has already asked for it.</summary>
        public bool Requested { get; set; }
    }

    /// <summary>What Home says about one of its rows (HomeData.About[row.Id]).</summary>
    public sealed class RowAbout
    {
        public string Subtitle { get; set; }
        public string Category { get; set; }
        /// <summary>Card id to a short label ("84 min", "New episodes").</summary>
        public Dictionary<string, string> Tags { get; set; } = new Dictionary<string, string>();
        /// <summary>Shown after the third card, marked Request.</summary>
        public List<RequestSuggestion> Requests { get; set; } = new List<RequestSuggestion>();
    }

    public sealed class MoodTile
    {
        public string Category { get; set; } = "";
        public string Name { get; set; } = "";
        public string Color { get; set; } = "#25262C";
        public Art Art { get; set; }
    }

    public sealed class Moods
    {
        public string After { get; set; } = "";
        public string Title { get; set; } = "";
        public List<MoodTile> Tiles { get; set; } = new List<MoodTile>();
    }

    /// <summary>A collection shown big ("Watch in one weekend").</summary>
    public sealed class Band
    {
        public string After { get; set; } = "";
        public string Eyebrow { get; set; } = "";
        public string Title { get; set; } = "";
        public string Subtitle { get; set; } = "";
        public string Category { get; set; } = "";
        public string Backdrop { get; set; }
        public List<TitleCard> Items { get; set; } = new List<TitleCard>();
        /// <summary>Card id to "8 episodes · 7 h".</summary>
        public Dictionary<string, string> Details { get; set; } = new Dictionary<string, string>();
    }

    public sealed class ChartItem
    {
        public int Rank { get; set; }
        /// <summary>movie or tv</summary>
        public string MediaType { get; set; } = "movie";
        public long TmdbId { get; set; }
        public string Title { get; set; } = "";
        public int? Year { get; set; }
        public string Overview { get; set; }
        public string Poster { get; set; }
        public string Backdrop { get; set; }
        public string TitleId { get; set; }
        public string Season { get; set; }
        /// <summary>Not here but requested: by this account (mine) or someone else (others).</summary>
        public string Requested { get; set; }
        /// <summary>On this profile's list, waiting for it to arrive.</summary>
        public bool Wanted { get; set; }
    }

    public sealed class Chart
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public string Service { get; set; }
        public string Kind { get; set; } = "popular";
        public string Week { get; set; }
        public List<ChartItem> Items { get; set; } = new List<ChartItem>();
        /// <summary>Titles like the #1 that the library already has.</summary>
        public List<ChartItem> Related { get; set; } = new List<ChartItem>();
    }

    public sealed class HomeData
    {
        public Hero Hero { get; set; }
        public List<Row> Rows { get; set; } = new List<Row>();
        public List<Chart> Charts { get; set; } = new List<Chart>();
        /// <summary>Row id to what Home says about it (a line, a category, card labels, titles to request).</summary>
        public Dictionary<string, RowAbout> About { get; set; } = new Dictionary<string, RowAbout>();
        public Moods Moods { get; set; }
        public Band Band { get; set; }
    }

    public sealed class Library
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public string Kind { get; set; } = "movies";
        public long Count { get; set; }
        public string CountLabel { get; set; } = "";
    }

    /// <summary>TMDB, IMDb, Rotten Tomatoes and Metacritic, as far as the server has them.</summary>
    public sealed class ExternalRatings
    {
        public double? Tmdb { get; set; }
        public double? Imdb { get; set; }
        public int? RottenTomatoes { get; set; }
        public int? Metacritic { get; set; }

        /// <summary>"TMDB 8.4 · Rotten Tomatoes 92% · IMDb 8.7"</summary>
        public string Line
        {
            get
            {
                var inv = System.Globalization.CultureInfo.InvariantCulture;
                var parts = new List<string>();
                if (Tmdb != null) parts.Add("TMDB " + Tmdb.Value.ToString("0.0", inv));
                if (RottenTomatoes != null) parts.Add("Rotten Tomatoes " + RottenTomatoes + "%");
                if (Imdb != null) parts.Add("IMDb " + Imdb.Value.ToString("0.0", inv));
                if (Metacritic != null) parts.Add("Metacritic " + Metacritic);
                return string.Join(" · ", parts);
            }
        }
    }

    /// <summary>Tagline, status, networks, studios, languages, countries and ids; empty on older servers.</summary>
    public sealed class TitleFacts
    {
        public string Tagline { get; set; }
        public string Status { get; set; }
        public List<string> Networks { get; set; } = new List<string>();
        public List<string> Studios { get; set; } = new List<string>();
        public string OriginalLanguage { get; set; }
        public List<string> SpokenLanguages { get; set; } = new List<string>();
        public List<string> Countries { get; set; } = new List<string>();
        public string ImdbId { get; set; }
        public long? TmdbId { get; set; }
    }

    /// <summary>One playable copy (file) of a title; see "Versions, editions and picking" in docs/api.md.</summary>
    public sealed class TitleVersion
    {
        public string FileId { get; set; } = "";
        public string Label { get; set; } = "";
        public string Edition { get; set; }
        public string Source { get; set; }
        public string Storage { get; set; } = "";
        public long Size { get; set; }
        public int Score { get; set; }
        public int? Resolution { get; set; }
        public string Hdr { get; set; }
        public string VideoCodec { get; set; }
        public int? AudioChannels { get; set; }
        public bool Atmos { get; set; }
        public int? BitrateKbps { get; set; }
        public bool Preferred { get; set; }
    }

    public sealed class TitleDetail
    {
        public string Id { get; set; } = "";
        public string Kind { get; set; } = "movie";
        public string Title { get; set; } = "";
        public int? Year { get; set; }
        public string Badge { get; set; }
        public Art Art { get; set; } = new Art();
        public string Meta { get; set; } = "";
        public double? Progress { get; set; }
        public bool Playable { get; set; } = true;
        public string Overview { get; set; }
        /// <summary>The overview with its formatting (newer servers); null when plain.</summary>
        [Newtonsoft.Json.JsonConverter(typeof(LenientRichConverter))]
        public List<RichBlock> OverviewRich { get; set; }
        public List<string> Genres { get; set; } = new List<string>();
        public long? RuntimeMs { get; set; }
        public string FirstAired { get; set; }
        public string LastAired { get; set; }
        public int? SeasonCount { get; set; }
        public int? EpisodeCount { get; set; }
        public int? ReadyCount { get; set; }
        public List<string> Tags { get; set; } = new List<string>();
        public TitleCard Next { get; set; }
        public List<TitleCard> Seasons { get; set; } = new List<TitleCard>();
        public bool InWatchlist { get; set; }
        /// <summary>Watched by this profile: a film or episode played, a show or season with every episode (newer servers).</summary>
        public bool Watched { get; set; }
        public bool Favorite { get; set; }
        public int? UserRating { get; set; }
        public double? Rating { get; set; }
        public ExternalRatings Ratings { get; set; }
        /// <summary>Every available copy of a movie or episode, best first.</summary>
        public List<TitleVersion> Versions { get; set; } = new List<TitleVersion>();
        public TitleFacts Facts { get; set; } = new TitleFacts();
        /// <summary>Age rating per country (PG-13, TV-MA...); empty on an older server or when there is none.</summary>
        public Dictionary<string, string> Certifications { get; set; } = new Dictionary<string, string>();
    }

    /// <summary>One page of a cursor-paged list; NextCursor is null on the last page.</summary>
    public sealed class Page<T>
    {
        public List<T> Items { get; set; } = new List<T>();
        public string NextCursor { get; set; }
    }

    public sealed class SearchResult
    {
        public List<TitleCard> Items { get; set; } = new List<TitleCard>();
        /// <summary>Matches left out of Items only because they sit in a category this profile hid (older servers send none).</summary>
        public List<TitleCard> Hidden { get; set; } = new List<TitleCard>();
    }

    public sealed class SourceStatus
    {
        public string Name { get; set; } = "";
        public bool Online { get; set; }
        public int? LatencyMs { get; set; }
    }

    public sealed class ServerStatus
    {
        public string Version { get; set; } = "";
        public long? IndexedBytes { get; set; }
        public long TotalBytes { get; set; }
        public long? IndexedFiles { get; set; }
        public long? TotalFiles { get; set; }
        public List<SourceStatus> Sources { get; set; } = new List<SourceStatus>();
        public long? MedianStartMs { get; set; }
        public string CastAppId { get; set; }
    }

    public static class LibraryFilters
    {
        public static readonly KeyValuePair<string, string>[] All =
        {
            new KeyValuePair<string, string>("all", "All"),
            new KeyValuePair<string, string>("unwatched", "Unwatched"),
            new KeyValuePair<string, string>("in-progress", "In progress"),
            new KeyValuePair<string, string>("binge-ready", "Binge ready"),
            new KeyValuePair<string, string>("returning", "Returning"),
        };

        public static readonly KeyValuePair<string, string>[] Sorts =
        {
            new KeyValuePair<string, string>("added", "Recently added"),
            new KeyValuePair<string, string>("title", "Title"),
            new KeyValuePair<string, string>("year", "Year"),
            new KeyValuePair<string, string>("released", "Released"),
        };
    }
}
