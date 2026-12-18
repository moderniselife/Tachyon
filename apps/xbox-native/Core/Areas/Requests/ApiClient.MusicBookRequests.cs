using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    // Music and book requests (Android's ApiClient.kt: musicSearch(), requestMusic(), bookSearch(), requestBook()...).
    public partial class ApiClient
    {
        /// <summary>GET /music/catalog/search: MusicBrainz artists and albums.</summary>
        public Task<RqMusicSearch> RqMusicSearchAsync(string q, CancellationToken ct = default(CancellationToken))
            => GetAsync<RqMusicSearch>("/music/catalog/search", Query("q", q), ct: ct);

        public Task<RqArtistAlbums> RqArtistAlbumsAsync(string mbid, CancellationToken ct = default(CancellationToken))
            => GetAsync<RqArtistAlbums>("/music/catalog/artists/" + Seg(mbid) + "/albums", ct: ct);

        public Task<RqMusicArtistPage> RqMusicArtistPageAsync(string mbid, CancellationToken ct = default(CancellationToken))
            => GetAsync<RqMusicArtistPage>("/music/catalog/artists/" + Seg(mbid), ct: ct);

        public Task<RqMusicAlbumPage> RqMusicAlbumPageAsync(string mbid, CancellationToken ct = default(CancellationToken))
            => GetAsync<RqMusicAlbumPage>("/music/catalog/albums/" + Seg(mbid), ct: ct);

        /// <summary>GET /music/requests; all: everyone's (what a manager sees).</summary>
        public Task<RqMusicRequestList> RqMusicRequestsAsync(bool all = false, CancellationToken ct = default(CancellationToken))
            => GetAsync<RqMusicRequestList>("/music/requests", Query("scope", all ? "all" : null), ct: ct);

        /// <summary>POST /music/requests: kind is artist, album or track.</summary>
        public Task<RqRequested> RqRequestMusicAsync(string kind, string mbid, bool watch = false, CancellationToken ct = default(CancellationToken))
            => PostAsync<RqRequested>("/music/requests", new { kind, mbid, watch }, ct);

        /// <summary>approve, decline (POST) or remove (DELETE).</summary>
        public Task RqMusicRequestActionAsync(string id, string action, CancellationToken ct = default(CancellationToken))
            => action == "remove" ? DeleteAsync("/music/requests/" + Seg(id), ct) : PostUnitAsync("/music/requests/" + Seg(id) + "/" + action, null, ct);

        /// <summary>GET /music/imports: the playlists being imported, and today's limit.</summary>
        public Task<RqPlaylistImports> RqPlaylistImportsAsync(CancellationToken ct = default(CancellationToken))
            => GetAsync<RqPlaylistImports>("/music/imports", ct: ct);

        public Task<RqPlaylistImport> RqImportPlaylistAsync(string url, string syncMode, CancellationToken ct = default(CancellationToken))
            => PostAsync<RqPlaylistImport>("/music/imports", new { url, syncMode }, ct);

        public Task RqSetImportSyncAsync(string id, string syncMode, CancellationToken ct = default(CancellationToken))
            => PutUnitAsync("/music/imports/" + Seg(id), new { syncMode }, ct);

        public Task RqStopImportAsync(string id, CancellationToken ct = default(CancellationToken))
            => DeleteAsync("/music/imports/" + Seg(id), ct);

        /// <summary>GET /books/catalog/search: Open Library, for the asked form (audiobook or ebook).</summary>
        public Task<RqBookSearch> RqBookSearchAsync(string q, string kind, CancellationToken ct = default(CancellationToken))
            => GetAsync<RqBookSearch>("/books/catalog/search", Query("q", q, "kind", kind), ct: ct);

        public Task<RqBookRequestList> RqBookRequestsAsync(bool all = false, CancellationToken ct = default(CancellationToken))
            => GetAsync<RqBookRequestList>("/books/requests", Query("scope", all ? "all" : null), ct: ct);

        public Task<RqRequested> RqRequestBookAsync(string kind, string work, CancellationToken ct = default(CancellationToken))
            => PostAsync<RqRequested>("/books/requests", new { kind, work }, ct);

        public Task RqBookRequestActionAsync(string id, string action, CancellationToken ct = default(CancellationToken))
            => action == "remove" ? DeleteAsync("/books/requests/" + Seg(id), ct) : PostUnitAsync("/books/requests/" + Seg(id) + "/" + action, null, ct);
    }
}
