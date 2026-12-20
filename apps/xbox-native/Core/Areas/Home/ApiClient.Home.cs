using System;
using System.Threading;
using System.Linq;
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

        /// <summary>A group (topics, decades...) or a node of the category tree: what is under it, a page at a time.</summary>
        public Task<TreeLevel> CategoryTreeAsync(string parent, string kind = "all", string cursor = null, int limit = 60, CancellationToken ct = default(CancellationToken))
            => GetAsync<TreeLevel>("/categories/tree", Query("parent", parent, "kind", kind, "cursor", cursor, "limit", limit.ToString(System.Globalization.CultureInfo.InvariantCulture)), null, null, ct);

        /// <summary>Names containing the text at every level of the tree.</summary>
        public async Task<System.Collections.Generic.List<TreeNode>> CategorySearchAsync(string q, string kind = "all", CancellationToken ct = default(CancellationToken))
        {
            var r = await GetAsync<TreeLevel>("/categories/tree", Query("q", q, "kind", kind, "limit", "40"), null, null, ct).ConfigureAwait(false);
            return r?.Items ?? new System.Collections.Generic.List<TreeNode>();
        }

        /// <summary>What a picked category id is called, with what it sits under: "Thrillers > Heist".</summary>
        public async Task<string> CategoryNameAsync(string id, CancellationToken ct = default(CancellationToken))
        {
            var r = await CategoryTreeAsync(id, "all", null, 1, ct).ConfigureAwait(false);
            var p = r?.Parent;
            if (p == null) return id;
            return string.Join(" > ", p.Path.Select(x => x.Name).Concat(new[] { p.Name }));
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
