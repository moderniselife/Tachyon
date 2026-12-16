using System.Globalization;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    // New & Hot (Android's ApiClient.kt: chartsPage(), newHot()).
    public partial class ApiClient
    {
        /// <summary>GET /charts: a country's charts (the server's own when region is null), with the countries there are.</summary>
        public async Task<ChartsResponse> ChartsPageAsync(string region = null, CancellationToken ct = default(CancellationToken))
            => await GetAsync<ChartsResponse>("/charts", Query("region", region), ct: ct).ConfigureAwait(false) ?? new ChartsResponse();

        /// <summary>GET /new-hot: For you (days 7) or Coming soon (days 60), filtered by a chip.</summary>
        public async Task<NewHotData> NewHotAsync(string chip = "all", string region = null, int days = 7, CancellationToken ct = default(CancellationToken))
            => await GetAsync<NewHotData>("/new-hot",
                Query("chip", chip, "region", region, "days", days.ToString(CultureInfo.InvariantCulture)), ct: ct).ConfigureAwait(false) ?? new NewHotData();
    }
}
