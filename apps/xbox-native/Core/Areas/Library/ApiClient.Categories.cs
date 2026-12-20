using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;

namespace Tachyon.Core
{
    // Category pills on Films, Shows and Search, and the profile's hide list (Android's ApiClient.kt hiddenCategories()).
    public partial class ApiClient
    {
        /// <summary>GET /categories/hidden: everything this profile may hide, and what it has hidden.</summary>
        public async Task<List<HideRow>> HiddenCategoriesAsync(CancellationToken ct = default(CancellationToken))
        {
            var r = await GetAsync<HideRows>("/categories/hidden", ct: ct).ConfigureAwait(false);
            return r?.Categories ?? new List<HideRow>();
        }

        /// <summary>PUT /categories/hidden: replaces the hide list; answers with every category and which are hidden.</summary>
        public async Task<List<HideRow>> SetHiddenCategoriesAsync(IEnumerable<string> ids, CancellationToken ct = default(CancellationToken))
        {
            var r = await PutAsync<HideRows>("/categories/hidden", new JObject { ["ids"] = new JArray(ids.ToArray()) }, ct).ConfigureAwait(false);
            return r?.Categories ?? new List<HideRow>();
        }
    }

    /// <summary>A category a profile may hide (Settings > Hide categories), and whether it has.</summary>
    public sealed class HideRow
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public string Group { get; set; } = "";
        public bool Hidden { get; set; }
    }

    public sealed class HideRows
    {
        public List<HideRow> Categories { get; set; } = new List<HideRow>();
    }

    /// <summary>The pills on Films, Shows and Search: genres, moods and where a title is from, several at once.</summary>
    public static class CategoryPills
    {
        static readonly string[] Groups = { "genres", "moods", "madeIn" };

        static int hiddenVersion;

        /// <summary>Goes up when the profile's hide list changes: cached screens (a library, Search) read again when it differs from what they showed.</summary>
        public static int HiddenVersion => System.Threading.Volatile.Read(ref hiddenVersion);

        public static void HiddenChanged() => System.Threading.Interlocked.Increment(ref hiddenVersion);

        public static List<CategoryRef> Pills(IEnumerable<CategoryGroup> all)
            => (all ?? Enumerable.Empty<CategoryGroup>()).Where(g => Groups.Contains(g.Id)).SelectMany(g => g.Items).ToList();

        /// <summary>Add or take away one id, keeping the order they were picked in.</summary>
        public static List<string> Toggled(IEnumerable<string> list, string id)
        {
            var l = list.ToList();
            if (!l.Remove(id)) l.Add(id);
            return l;
        }

        /// <summary>The picked ones first, then the rest in the server's order.</summary>
        public static List<CategoryRef> Ordered(IList<CategoryRef> pills, IList<string> selected)
            => selected.Select(id => pills.FirstOrDefault(p => p.Id == id) ?? new CategoryRef { Id = id, Name = id })
                .Concat(pills.Where(p => !selected.Contains(p.Id))).ToList();

        /// <summary>The ids as the server reads them: <c>action,british</c>; null for none.</summary>
        public static string Join(IEnumerable<string> ids)
        {
            var l = ids?.ToList();
            return l == null || l.Count == 0 ? null : string.Join(",", l);
        }
    }
}
