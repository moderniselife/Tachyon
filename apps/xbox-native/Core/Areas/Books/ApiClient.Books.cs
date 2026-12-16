using System;
using System.Globalization;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;

namespace Tachyon.Core
{
    // Books (Android's ApiClient.kt books(), book(), saveBookProgress()).
    public partial class ApiClient
    {
        /// <summary>GET /books: one page. kind is ebook, comic or audiobook (null for all); q narrows to matching titles, authors or series.</summary>
        public async Task<Page<BookCard>> BooksAsync(string libraryId, string kind, string cursor, int limit = 100, string q = null, CancellationToken ct = default(CancellationToken))
            => await GetAsync<Page<BookCard>>("/books",
                Query("library", libraryId, "kind", kind, "cursor", cursor, "limit", limit.ToString(CultureInfo.InvariantCulture), "q", q), ct: ct).ConfigureAwait(false)
               ?? new Page<BookCard>();

        /// <summary>GET /books/{id}.</summary>
        public Task<BookDetail> BookAsync(string id, CancellationToken ct = default(CancellationToken))
            => GetAsync<BookDetail>("/books/" + Uri.EscapeDataString(id ?? ""), ct: ct);

        /// <summary>PUT /books/{id}/progress: the place (milliseconds for an audiobook) and how far through, 0 to 1.</summary>
        public Task SaveBookProgressAsync(string id, long positionMs, double percent, bool? finished = null, CancellationToken ct = default(CancellationToken))
        {
            var body = new JObject
            {
                ["position"] = positionMs.ToString(CultureInfo.InvariantCulture),
                ["percent"] = percent,
            };
            if (finished.HasValue) body["finished"] = finished.Value;
            return PutUnitAsync("/books/" + Uri.EscapeDataString(id ?? "") + "/progress", body, ct);
        }
    }
}
