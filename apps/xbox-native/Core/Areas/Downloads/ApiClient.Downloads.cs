using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core.Playback;

namespace Tachyon.Core
{
    // Offline downloads (Android's ApiClient.kt: downloads(), createDownload(), deleteDownload(), reportOfflineProgress()).
    public partial class ApiClient
    {
        /// <summary>GET /downloads: this profile's jobs, newest first.</summary>
        public async Task<List<ServerDownload>> DownloadsAsync(CancellationToken ct = default(CancellationToken))
            => await GetAsync<List<ServerDownload>>("/downloads", ct: ct).ConfigureAwait(false) ?? new List<ServerDownload>();

        /// <summary>POST /titles/{id}/downloads: asks the server to prepare a movie or episode at a quality.</summary>
        public Task<ServerDownload> CreateDownloadAsync(string titleId, string quality, DeviceProfile profile, string fileId = null, CancellationToken ct = default(CancellationToken))
            => PostAsync<ServerDownload>("/titles/" + Uri.EscapeDataString(titleId ?? "") + "/downloads",
                new NewDownloadBody { Quality = quality, Profile = profile, FileId = fileId }, ct);

        /// <summary>DELETE /downloads/{id}: cancels a running job or removes a finished one.</summary>
        public Task DeleteDownloadAsync(string id, CancellationToken ct = default(CancellationToken))
            => DeleteAsync("/downloads/" + Uri.EscapeDataString(id ?? ""), ct);

        /// <summary>POST /titles/{id}/progress-offline: what was watched with no network; the server keeps the newer of this and its own.</summary>
        public Task ReportOfflineProgressAsync(string titleId, long positionMs, bool played, string atIso, CancellationToken ct = default(CancellationToken))
            => PostUnitAsync("/titles/" + Uri.EscapeDataString(titleId ?? "") + "/progress-offline",
                new OfflineProgressBody { PositionMs = positionMs, Played = played, At = atIso }, ct);
    }
}
