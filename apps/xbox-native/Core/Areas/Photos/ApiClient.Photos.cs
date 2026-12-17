using System.Globalization;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    // Photos (Android's ApiClient.kt photos()).
    public partial class ApiClient
    {
        /// <summary>GET /photos: one page of a photos library's timeline, newest first.</summary>
        public async Task<Page<PhotoCard>> PhotosAsync(string libraryId, string cursor, int limit = 120, CancellationToken ct = default(CancellationToken))
            => await GetAsync<Page<PhotoCard>>("/photos",
                Query("library", libraryId, "cursor", cursor, "limit", limit.ToString(CultureInfo.InvariantCulture)), ct: ct).ConfigureAwait(false)
               ?? new Page<PhotoCard>();
    }
}
