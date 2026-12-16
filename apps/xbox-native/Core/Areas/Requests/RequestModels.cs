using System.Collections.Generic;

namespace Tachyon.Core
{
    // Requests (Android's Models4.kt: MediaRequest). The status and the create call are the Title area's
    // (TitleRequestsStatus, TitleCreateRequestAsync), the TMDB search is Search's (OutsideHit, SearchOutsideAsync).

    /// <summary>One request: of a film, or a show's seasons.</summary>
    public sealed class MediaRequest
    {
        public string Id { get; set; } = "";
        public string User { get; set; } = "";
        public string MediaType { get; set; } = "movie";
        public long TmdbId { get; set; }
        public string Title { get; set; } = "";
        public int? Year { get; set; }
        public string Poster { get; set; }
        public List<int> Seasons { get; set; }
        /// <summary>pending, approved, sent, searching, processing, partial, available, declined, failed...</summary>
        public string Status { get; set; } = "pending";
        public string CreatedAt { get; set; } = "";
        /// <summary>Set once the library has it.</summary>
        public string TitleId { get; set; }
    }

    sealed class MediaRequestList
    {
        public List<MediaRequest> Items { get; set; } = new List<MediaRequest>();
    }

    /// <summary>A request's state as a tone (for the colour of its dot) and a few words.</summary>
    public sealed class RequestState
    {
        public RequestState(string tone, string label) { Tone = tone; Label = label; }
        /// <summary>ready, wait, muted or accent.</summary>
        public string Tone { get; }
        public string Label { get; }
    }
}
