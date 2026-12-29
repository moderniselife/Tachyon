using System.Collections.Generic;

namespace Tachyon.Core
{
    // "Not sure what to watch?" (GET /what-to-watch, docs/api.md "What to watch").

    /// <summary>A suggestion: a title card plus why, how long it is and what it is about.</summary>
    public sealed class WhatPick
    {
        public string Id { get; set; } = "";
        public string Kind { get; set; } = "movie";
        public string Title { get; set; } = "";
        public int? Year { get; set; }
        public string Badge { get; set; }
        public Art Art { get; set; } = new Art();
        public string Meta { get; set; } = "";
        public bool Playable { get; set; } = true;
        /// <summary>A sentence: "Because you loved X. A cozy pick, easy to settle into."</summary>
        public string Reason { get; set; } = "";
        /// <summary>"1 h 24 min" or "8 episodes · 7 h".</summary>
        public string Detail { get; set; }
        public string Overview { get; set; }
    }

    public sealed class WhatToWatchData
    {
        /// <summary>Best first; the first is the big pick.</summary>
        public List<WhatPick> Picks { get; set; } = new List<WhatPick>();
        /// <summary>"time" and/or "mood" when nothing fit them and they were set aside.</summary>
        public List<string> Loosened { get; set; } = new List<string>();
        /// <summary>started, rewatch and gems (left out when they have under three titles).</summary>
        public List<DiscoverRow> Shelves { get; set; } = new List<DiscoverRow>();
        public bool Personalised { get; set; }
    }
}
