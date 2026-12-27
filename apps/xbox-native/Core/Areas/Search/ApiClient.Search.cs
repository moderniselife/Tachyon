using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    // Search (Android's ApiClient.kt: search(), requestSearch()).
    public partial class ApiClient
    {
        /// <summary>GET /search: what the library has that matches.</summary>
        public async Task<List<TitleCard>> SearchTitlesAsync(string text, CancellationToken ct = default(CancellationToken), IEnumerable<string> categories = null)
            => (await SearchAllAsync(text, ct, categories).ConfigureAwait(false)).Items;

        /// <summary>GET /search with the matches in categories this profile hid kept apart (Search's collapsed "Hidden by you").</summary>
        public async Task<SearchResult> SearchAllAsync(string text, CancellationToken ct = default(CancellationToken), IEnumerable<string> categories = null)
        {
            var r = await GetAsync<SearchResult>("/search", Query("q", text, "categories", CategoryPills.Join(categories)), ct: ct).ConfigureAwait(false);
            return new SearchResult { Items = r?.Items ?? new List<TitleCard>(), Hidden = r?.Hidden ?? new List<TitleCard>() };
        }

        /// <summary>GET /requests/search: TMDB matches, to find what the library doesn't have (those with no TitleId).</summary>
        public async Task<List<OutsideHit>> SearchOutsideAsync(string text, CancellationToken ct = default(CancellationToken))
        {
            var r = await GetAsync<OutsideHits>("/requests/search", Query("q", text), ct: ct).ConfigureAwait(false);
            return r?.Items ?? new List<OutsideHit>();
        }

        /// <summary>GET /music/search: the library's own artists, albums and songs that match (Search's Music chip).</summary>
        public async Task<LibraryMusicSearch> SearchLibraryMusicAsync(string text, CancellationToken ct = default(CancellationToken))
            => await GetAsync<LibraryMusicSearch>("/music/search", Query("q", text), ct: ct).ConfigureAwait(false) ?? new LibraryMusicSearch();
    }

    /// <summary>What the music library has for a typed text (LibraryMusicSearch in Android's Models2.kt).</summary>
    public sealed class LibraryMusicSearch
    {
        public List<ArtistCard> Artists { get; set; } = new List<ArtistCard>();
        public List<AlbumCard> Albums { get; set; } = new List<AlbumCard>();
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
