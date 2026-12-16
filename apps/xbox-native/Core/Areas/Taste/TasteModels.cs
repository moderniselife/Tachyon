using System.Collections.Generic;

namespace Tachyon.Core
{
    // Taste and Discover (Android's data/Taste.kt): what a profile told us it loves, asked once per profile
    // on whichever device opens first, and the Discover page Search shows before anything is typed.

    /// <summary>A genre to pick in onboarding, or a chip on Discover.</summary>
    public sealed class GenreOption
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public string Art { get; set; }
    }

    public sealed class GenrePicks
    {
        public List<string> Love { get; set; } = new List<string>();
        public List<string> Avoid { get; set; } = new List<string>();
    }

    public sealed class Taste
    {
        /// <summary>Ask: this profile has neither finished nor skipped the onboarding.</summary>
        public bool NeedsOnboarding { get; set; }
        public bool Onboarded { get; set; }
        public bool Skipped { get; set; }
        public GenrePicks Genres { get; set; } = new GenrePicks();
        /// <summary>Hearted shows and movies.</summary>
        public List<TitleCard> Titles { get; set; } = new List<TitleCard>();
    }

    /// <summary>What to save: only the parts that are set are sent.</summary>
    public sealed class TasteUpdate
    {
        public GenrePicks Genres { get; set; }
        /// <summary>The whole set of loved titles (replaces the hearted shows and movies).</summary>
        public List<string> Titles { get; set; }
        public bool? Done { get; set; }
        public bool? Skip { get; set; }
    }

    /// <summary>Tonight's pick: a title card plus why, the overview and the clear logo.</summary>
    public sealed class DiscoverPick
    {
        public string Id { get; set; } = "";
        public string Kind { get; set; } = "movie";
        public string Title { get; set; } = "";
        public int? Year { get; set; }
        public string Badge { get; set; }
        public Art Art { get; set; } = new Art();
        public string Meta { get; set; } = "";
        public bool Playable { get; set; } = true;
        public string Reason { get; set; } = "";
        public string Overview { get; set; }
        public string Logo { get; set; }
    }

    public sealed class DiscoverRow
    {
        public string Id { get; set; } = "";
        public string Title { get; set; } = "";
        public string Subtitle { get; set; }
        /// <summary>poster or landscape.</summary>
        public string Style { get; set; } = "poster";
        /// <summary>Title cards; each may carry a Reason.</summary>
        public List<TitleCard> Items { get; set; } = new List<TitleCard>();

        public bool Landscape => Style == "landscape";
    }

    /// <summary>A row of films and shows the server doesn't have, to request; shown after the first <see cref="After"/> library rows.</summary>
    public sealed class RequestRow
    {
        public string Id { get; set; } = "";
        public string Title { get; set; } = "";
        public string Subtitle { get; set; }
        public int After { get; set; }
        public List<RequestSuggestion> Items { get; set; } = new List<RequestSuggestion>();
    }

    /// <summary>One entry of the Discover page in order: a library row, or a row to request placed among them.</summary>
    public sealed class DiscoverSection
    {
        public DiscoverRow Library { get; set; }
        public RequestRow Request { get; set; }
        public string Key => Library != null ? "library-" + Library.Id : "request-" + Request?.Id;
    }

    public sealed class DiscoverPage
    {
        public DiscoverPick Pick { get; set; }
        public List<GenreOption> Genres { get; set; } = new List<GenreOption>();
        public List<DiscoverRow> Rows { get; set; } = new List<DiscoverRow>();
        /// <summary>False while there is nothing to go on yet and the page is a shuffle.</summary>
        public bool Personalised { get; set; }
        /// <summary>Search only: films and shows not on the server, to request (none from older servers).</summary>
        public List<RequestRow> RequestRows { get; set; } = new List<RequestRow>();

        /// <summary>The library rows with the rows to request placed among them (DiscoverPage.sections() on Android).</summary>
        public List<DiscoverSection> Sections()
        {
            var list = new List<DiscoverSection>();
            foreach (var r in RequestRows) if (r.After == 0) list.Add(new DiscoverSection { Request = r });
            for (var i = 0; i < Rows.Count; i++)
            {
                list.Add(new DiscoverSection { Library = Rows[i] });
                foreach (var r in RequestRows) if (r.After == i + 1) list.Add(new DiscoverSection { Request = r });
            }
            foreach (var r in RequestRows) if (r.After > Rows.Count) list.Add(new DiscoverSection { Request = r });
            return list;
        }
    }
}
