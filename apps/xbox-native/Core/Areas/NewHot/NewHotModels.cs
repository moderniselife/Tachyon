using System.Collections.Generic;

namespace Tachyon.Core
{
    // New & Hot (Android's Charts.kt and Categories.kt: ChartsResponse, NewHotForYou and its parts). Mirrors docs/api.md.

    public sealed class ChartRegion
    {
        public string Code { get; set; } = "";
        public string Name { get; set; } = "";
    }

    /// <summary>GET /charts: every chart for a country, and the countries there are.</summary>
    public sealed class ChartsResponse
    {
        public List<Chart> Charts { get; set; } = new List<Chart>();
        public string Region { get; set; }
        public List<ChartRegion> Regions { get; set; } = new List<ChartRegion>();
    }

    public sealed class NewHotChip
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
    }

    /// <summary>Something coming out on a date: a new season of a show the profile watches, a request, a film like ones they finish.</summary>
    public sealed class NewHotComing
    {
        /// <summary>YYYY-MM-DD</summary>
        public string Date { get; set; } = "";
        public string Title { get; set; } = "";
        public string Reason { get; set; } = "";
        public string Tags { get; set; } = "";
        public string Backdrop { get; set; }
        public string TitleId { get; set; }
        public string MediaType { get; set; } = "movie";
        public long? TmdbId { get; set; }
        /// <summary>remind, listed, request, requested or none.</summary>
        public string Action { get; set; } = "none";
    }

    public sealed class NewHotTopEntry
    {
        public int Rank { get; set; }
        public ChartItem Item { get; set; } = new ChartItem();
        /// <summary>library, requested or none.</summary>
        public string Status { get; set; } = "none";
        public string Detail { get; set; } = "";
    }

    public sealed class NewHotTopList
    {
        public string Title { get; set; } = "";
        public string Subtitle { get; set; } = "";
        public List<NewHotTopEntry> Items { get; set; } = new List<NewHotTopEntry>();
    }

    public sealed class NewHotWatching
    {
        public TitleCard Card { get; set; } = new TitleCard();
        public int People { get; set; }
    }

    public sealed class NewHotArrived
    {
        public TitleCard Card { get; set; } = new TitleCard();
        public string Tag { get; set; } = "";
    }

    /// <summary>GET /new-hot: For you (days 7) or Coming soon (days 60), for one category chip.</summary>
    public sealed class NewHotData
    {
        public string Region { get; set; } = "";
        public string RegionName { get; set; } = "";
        public List<NewHotChip> Chips { get; set; } = new List<NewHotChip>();
        public string Chip { get; set; } = "all";
        public List<NewHotComing> Coming { get; set; } = new List<NewHotComing>();
        /// <summary>"Coming this week", "Coming up for you" or "Coming soon".</summary>
        public string ComingTitle { get; set; }
        public string ComingSubtitle { get; set; }
        public NewHotTopList Top { get; set; }
        public List<NewHotWatching> Watching { get; set; } = new List<NewHotWatching>();
        public List<NewHotArrived> Arrived { get; set; } = new List<NewHotArrived>();
    }
}
