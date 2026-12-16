using System;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;

namespace Tachyon.Core
{
    // Home, categories and what the rows showed (Android's ApiClient.kt "browsing" and reportImpressions()).
    public partial class ApiClient
    {
        /// <summary>The billboard, the rows, the charts, the mood tiles and the weekend band (GET /home).</summary>
        public async Task<HomeData> HomeAsync(CancellationToken ct = default(CancellationToken))
            => await GetAsync<HomeData>("/home", null, null, null, ct).ConfigureAwait(false) ?? new HomeData();

        /// <summary>Every way into the library, grouped. kind: all, shows or movies.</summary>
        public async Task<System.Collections.Generic.List<CategoryGroup>> CategoriesAsync(string kind = "all", CancellationToken ct = default(CancellationToken))
        {
            var res = await GetAsync<CategoryGroups>("/categories", Query("kind", kind), null, null, ct).ConfigureAwait(false);
            return res?.Groups ?? new System.Collections.Generic.List<CategoryGroup>();
        }

        /// <summary>One category's page. with: a narrowing chip's id; sort: see <see cref="CategorySorts"/>.</summary>
        public async Task<CategoryPage> CategoryAsync(string id, string kind = "all", string with = null, string sort = "best",
            int limit = 24, string cursor = null, CancellationToken ct = default(CancellationToken))
        {
            var query = Query("kind", kind, "with", with, "sort", sort, "limit", limit.ToString(System.Globalization.CultureInfo.InvariantCulture), "cursor", cursor);
            var page = await GetAsync<CategoryPage>("/categories/" + Uri.EscapeDataString(id ?? ""), query, null, null, ct).ConfigureAwait(false);
            return page ?? new CategoryPage { Id = id ?? "" };
        }

        /// <summary>Asks for a title the library doesn't have, from a category page (POST /requests).</summary>
        public Task AskForTitleAsync(string mediaType, long tmdbId, CancellationToken ct = default(CancellationToken))
            => PostUnitAsync("/requests", new JObject { ["mediaType"] = mediaType, ["tmdbId"] = tmdbId }, ct);

        /// <summary>Sends a batch from <see cref="ImpressionLog.Take"/> (POST /events/impressions).</summary>
        public Task ReportImpressionsAsync(string body, CancellationToken ct = default(CancellationToken))
            => PostUnitAsync("/events/impressions", body, ct);
    }
}
