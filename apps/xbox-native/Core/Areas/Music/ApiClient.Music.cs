using System;
using System.Globalization;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    // The music library (Android's ApiClient.kt: artists(), artist(), albums(), album(), musicQueue(), musicPicks()).
    public partial class ApiClient
    {
        public async Task<Page<ArtistCard>> ArtistsAsync(string libraryId, string cursor, int limit = 100, CancellationToken ct = default(CancellationToken))
            => await GetAsync<Page<ArtistCard>>("/music/artists", Query("library", libraryId, "cursor", cursor, "limit", limit.ToString(CultureInfo.InvariantCulture)), ct: ct).ConfigureAwait(false)
               ?? new Page<ArtistCard>();

        public Task<ArtistDetail> ArtistAsync(string id, CancellationToken ct = default(CancellationToken))
            => GetAsync<ArtistDetail>("/music/artists/" + Uri.EscapeDataString(id ?? ""), ct: ct);

        /// <summary>One page of albums; sort is title, year or artist.</summary>
        public async Task<Page<AlbumCard>> AlbumsAsync(string libraryId, string sort, string cursor, int limit = 100, CancellationToken ct = default(CancellationToken))
            => await GetAsync<Page<AlbumCard>>("/music/albums", Query("library", libraryId, "sort", sort, "cursor", cursor, "limit", limit.ToString(CultureInfo.InvariantCulture)), ct: ct).ConfigureAwait(false)
               ?? new Page<AlbumCard>();

        public Task<AlbumDetail> AlbumAsync(string id, CancellationToken ct = default(CancellationToken))
            => GetAsync<AlbumDetail>("/music/albums/" + Uri.EscapeDataString(id ?? ""), ct: ct);

        /// <summary>POST /music/queue: the tracks to play, in order (shuffled by the server when asked), with the address of each.</summary>
        public async Task<MusicQueue> MusicQueueAsync(MusicQueueRequest request, CancellationToken ct = default(CancellationToken))
            => await PostAsync<MusicQueue>("/music/queue", request, ct).ConfigureAwait(false) ?? new MusicQueue();

        /// <summary>GET /music/discover: rows of albums picked for this profile.</summary>
        public async Task<MusicPicks> MusicPicksAsync(string libraryId, CancellationToken ct = default(CancellationToken))
            => await GetAsync<MusicPicks>("/music/discover", Query("library", libraryId), ct: ct).ConfigureAwait(false) ?? new MusicPicks();
    }
}
