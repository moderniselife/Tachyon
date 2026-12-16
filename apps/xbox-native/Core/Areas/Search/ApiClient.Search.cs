using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    // Search (Android's ApiClient.kt: search(), requestSearch()).
    public partial class ApiClient
    {
        /// <summary>GET /search: what the library has that matches.</summary>
        public async Task<List<TitleCard>> SearchTitlesAsync(string text, CancellationToken ct = default(CancellationToken))
        {
            var r = await GetAsync<SearchResult>("/search", Query("q", text), ct: ct).ConfigureAwait(false);
            return r?.Items ?? new List<TitleCard>();
        }

        /// <summary>GET /requests/search: TMDB matches, to find what the library doesn't have (those with no TitleId).</summary>
        public async Task<List<OutsideHit>> SearchOutsideAsync(string text, CancellationToken ct = default(CancellationToken))
        {
            var r = await GetAsync<OutsideHits>("/requests/search", Query("q", text), ct: ct).ConfigureAwait(false);
            return r?.Items ?? new List<OutsideHit>();
        }
    }

    /// <summary>A search match from TMDB. Without a <see cref="TitleId"/> the library doesn't have it.</summary>
    public sealed class OutsideHit
    {
        /// <summary>movie or tv</summary>
        public string MediaType { get; set; } = "movie";
        public long TmdbId { get; set; }
        public string Title { get; set; } = "";
        public int? Year { get; set; }
        public string Overview { get; set; }
        public string Poster { get; set; }
        /// <summary>none, pending, processing, partial, available...</summary>
        public string Status { get; set; } = "none";
        public string TitleId { get; set; }

        /// <summary>Someone has already asked for it.</summary>
        public bool Asked => Status == "pending" || Status == "processing" || Status == "partial";
    }

    public sealed class OutsideHits
    {
        public List<OutsideHit> Items { get; set; } = new List<OutsideHit>();
    }
}
