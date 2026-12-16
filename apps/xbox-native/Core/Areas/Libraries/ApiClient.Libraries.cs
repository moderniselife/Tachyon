using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    // The libraries list (Android's ApiClient.libraries()). Home uses it for its Shows and Movies chips.
    // A library's titles (LibraryTitlesAsync) are the Library screen's: see Core/Areas/Library.
    public partial class ApiClient
    {
        /// <summary>Every library the profile can see (GET /libraries).</summary>
        public async Task<List<Library>> LibrariesAsync(CancellationToken ct = default(CancellationToken))
            => await GetAsync<List<Library>>("/libraries", null, null, null, ct).ConfigureAwait(false) ?? new List<Library>();
    }
}
