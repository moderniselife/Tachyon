using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    // Requests (Android's ApiClient.kt: myRequests(), cancelRequest()).
    public partial class ApiClient
    {
        /// <summary>GET /requests: this account's requests, newest first.</summary>
        public async Task<List<MediaRequest>> MyRequestsAsync(CancellationToken ct = default(CancellationToken))
            => (await GetAsync<MediaRequestList>("/requests", ct: ct).ConfigureAwait(false))?.Items ?? new List<MediaRequest>();

        /// <summary>DELETE /requests/{id}: takes a request back.</summary>
        public Task CancelRequestAsync(string id, CancellationToken ct = default(CancellationToken))
            => DeleteAsync("/requests/" + Seg(id), ct);
    }
}
