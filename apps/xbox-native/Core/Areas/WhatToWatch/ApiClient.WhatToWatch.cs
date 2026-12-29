using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    // "Not sure what to watch?" (Android's ApiClient.kt: whatToWatch()).
    public partial class ApiClient
    {
        /// <summary>GET /what-to-watch with the answers so far (see <see cref="WhatAnswers.Query"/>).</summary>
        public async Task<WhatToWatchData> WhatToWatchAsync(WhatAnswers answers = null, CancellationToken ct = default(CancellationToken))
            => await GetAsync<WhatToWatchData>("/what-to-watch", (answers ?? new WhatAnswers()).Query(), ct: ct).ConfigureAwait(false)
               ?? new WhatToWatchData();
    }
}
