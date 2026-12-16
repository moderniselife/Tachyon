using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;

namespace Tachyon.Core
{
    // My List, Loved, collections and playlists (Android's ApiClient.kt: watchlist(), favorites(), collections(),
    // collection(), collectionTitles(), playlists(), playlist(), removeFromPlaylist(), deletePlaylist()).
    // Putting a title on My List, the "coming to My List" list and creating a playlist with titles are the Title area's.
    public partial class ApiClient
    {
        /// <summary>GET /watchlist: My List, one page; pass the previous page's NextCursor to carry on.</summary>
        public async Task<Page<TitleCard>> WatchlistAsync(string cursor, int limit = 60, CancellationToken ct = default(CancellationToken))
            => await GetAsync<Page<TitleCard>>("/watchlist", Query("cursor", cursor, "limit", limit.ToString(System.Globalization.CultureInfo.InvariantCulture)), ct: ct).ConfigureAwait(false)
               ?? new Page<TitleCard>();

        /// <summary>GET /favorites: what this profile hearted, newest first.</summary>
        public async Task<List<TitleCard>> FavoritesAsync(int limit = 60, CancellationToken ct = default(CancellationToken))
            => (await GetAsync<Page<TitleCard>>("/favorites", Query("limit", limit.ToString(System.Globalization.CultureInfo.InvariantCulture)), ct: ct).ConfigureAwait(false))?.Items
               ?? new List<TitleCard>();

        /// <summary>GET /collections: the ones worth browsing, or found by name; sorted by size or (byName) A to Z.</summary>
        public async Task<List<CollectionSummary>> CollectionsListAsync(string query = null, bool byName = false, CancellationToken ct = default(CancellationToken))
            => await GetAsync<List<CollectionSummary>>("/collections", Query("q", query, "sort", byName ? "name" : null), ct: ct).ConfigureAwait(false)
               ?? new List<CollectionSummary>();

        public Task<CollectionSummary> CollectionInfoAsync(string id, CancellationToken ct = default(CancellationToken))
            => GetAsync<CollectionSummary>("/collections/" + Seg(id), ct: ct);

        public async Task<Page<TitleCard>> CollectionTitlesAsync(string id, string cursor, int limit = 60, CancellationToken ct = default(CancellationToken))
            => await GetAsync<Page<TitleCard>>("/collections/" + Seg(id) + "/titles",
                   Query("cursor", cursor, "limit", limit.ToString(System.Globalization.CultureInfo.InvariantCulture)), ct: ct).ConfigureAwait(false)
               ?? new Page<TitleCard>();

        public async Task<List<VideoPlaylistSummary>> VideoPlaylistsAsync(CancellationToken ct = default(CancellationToken))
            => await GetAsync<List<VideoPlaylistSummary>>("/playlists", ct: ct).ConfigureAwait(false) ?? new List<VideoPlaylistSummary>();

        public Task<VideoPlaylistDetail> VideoPlaylistAsync(string id, CancellationToken ct = default(CancellationToken))
            => GetAsync<VideoPlaylistDetail>("/playlists/" + Seg(id), ct: ct);

        /// <summary>POST /playlists: a new, empty playlist.</summary>
        public Task<VideoPlaylistSummary> CreateVideoPlaylistAsync(string name, CancellationToken ct = default(CancellationToken))
            => PostAsync<VideoPlaylistSummary>("/playlists", new JObject { ["name"] = name }, ct);

        public Task RemoveFromVideoPlaylistAsync(string id, string itemId, CancellationToken ct = default(CancellationToken))
            => DeleteAsync("/playlists/" + Seg(id) + "/items/" + Seg(itemId), ct);

        public Task DeleteVideoPlaylistAsync(string id, CancellationToken ct = default(CancellationToken))
            => DeleteAsync("/playlists/" + Seg(id), ct);
    }
}
