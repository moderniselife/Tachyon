using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    // Library lists and one library's titles (Android's ApiClient.kt libraries() and libraryTitles()).
    public partial class ApiClient
    {
        /// <summary>GET /libraries: every library the profile can see (movies, shows, anime, music, photos, books).</summary>
        public async Task<List<Library>> LibraryListAsync(CancellationToken ct = default(CancellationToken))
            => await GetAsync<List<Library>>("/libraries", ct: ct).ConfigureAwait(false) ?? new List<Library>();

        /// <summary>GET /libraries/{id}/titles: one page of titles. Pass the previous page's NextCursor to carry on.</summary>
        public async Task<Page<TitleCard>> LibraryTitlesAsync(string libraryId, string filter, string sort, string cursor, int limit = 60,
            CancellationToken ct = default(CancellationToken), IEnumerable<string> categories = null)
        {
            // categories: only titles in all of them
            var q = Query("filter", filter, "sort", sort, "limit", limit.ToString(System.Globalization.CultureInfo.InvariantCulture), "cursor", cursor, "categories", CategoryPills.Join(categories));
            return await GetAsync<Page<TitleCard>>("/libraries/" + Uri.EscapeDataString(libraryId ?? "") + "/titles", q, ct: ct).ConfigureAwait(false)
                ?? new Page<TitleCard>();
        }
    }
}
