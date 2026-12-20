using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    // Music playlists (web/src/api/musicPlaylists.ts).
    public partial class ApiClient
    {
        public async Task<List<MusicPlaylistCard>> MusicPlaylistsAsync(CancellationToken ct = default(CancellationToken))
            => (await GetAsync<MusicPlaylistList>("/music/playlists", ct: ct).ConfigureAwait(false))?.Items ?? new List<MusicPlaylistCard>();

        public Task<MusicPlaylistDetail> MusicPlaylistAsync(string id, CancellationToken ct = default(CancellationToken))
            => GetAsync<MusicPlaylistDetail>("/music/playlists/" + Uri.EscapeDataString(id ?? ""), ct: ct);

        /// <summary>POST /music/playlists: a new playlist, optionally with tracks already in it.</summary>
        public Task<MusicPlaylistDetail> CreateMusicPlaylistAsync(string name, IEnumerable<string> trackIds = null, CancellationToken ct = default(CancellationToken))
            => PostAsync<MusicPlaylistDetail>("/music/playlists", new { name, trackIds }, ct);

        public Task<MusicPlaylistDetail> RenameMusicPlaylistAsync(string id, string name, CancellationToken ct = default(CancellationToken))
            => PatchAsync<MusicPlaylistDetail>("/music/playlists/" + Uri.EscapeDataString(id ?? ""), new { name }, ct);

        public Task DeleteMusicPlaylistAsync(string id, CancellationToken ct = default(CancellationToken))
            => DeleteAsync("/music/playlists/" + Uri.EscapeDataString(id ?? ""), ct);

        public Task<MusicPlaylistDetail> AddToMusicPlaylistAsync(string id, IEnumerable<string> trackIds, CancellationToken ct = default(CancellationToken))
            => PostAsync<MusicPlaylistDetail>("/music/playlists/" + Uri.EscapeDataString(id ?? "") + "/tracks", new { trackIds }, ct);

        public Task RemoveFromMusicPlaylistAsync(string id, string itemId, CancellationToken ct = default(CancellationToken))
            => DeleteAsync("/music/playlists/" + Uri.EscapeDataString(id ?? "") + "/tracks/" + Uri.EscapeDataString(itemId ?? ""), ct);

        /// <summary>PUT /music/playlists/{id}/order: every entry's id once, in the new order.</summary>
        public Task<MusicPlaylistDetail> ReorderMusicPlaylistAsync(string id, IEnumerable<string> itemIds, CancellationToken ct = default(CancellationToken))
            => PutAsync<MusicPlaylistDetail>("/music/playlists/" + Uri.EscapeDataString(id ?? "") + "/order", new { itemIds }, ct);
    }
}
