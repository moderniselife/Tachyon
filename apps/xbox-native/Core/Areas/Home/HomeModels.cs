using System;
using System.Collections.Generic;
using System.Globalization;

namespace Tachyon.Core
{
    // Categories (docs/api.md "Categories and New & Hot"): the sheet and a page per category.
    // Ported from Android's data/Categories.kt. HomeData, Row, Hero, Moods and Band are in Models.cs.

    public sealed class CategoryRef
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public int Count { get; set; }
        /// <summary>There may be sub-categories to drill into (GET /categories/tree).</summary>
        public bool HasChildren { get; set; }
    }

    /// <summary>
    /// One node of the category tree. Ids are dotted paths (<c>thrillers.kw-heist</c>): a node's titles are the ones in all of
    /// its parts, so ticking a parent includes everything under it.
    /// </summary>
    public sealed class TreeNode
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public int Count { get; set; }
        public bool HasChildren { get; set; }
        /// <summary>What it sits under, outermost first (search results).</summary>
        public List<string> Path { get; set; } = new List<string>();
        public bool Hidden { get; set; }
        /// <summary>Something above it is hidden, so it is too.</summary>
        public bool HiddenAbove { get; set; }

        public CategoryRef Ref() => new CategoryRef { Id = Id, Name = Name, Count = Count, HasChildren = HasChildren };
    }

    public sealed class TreeCrumb
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
    }

    public sealed class TreeParent
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public int Count { get; set; }
        public List<TreeCrumb> Path { get; set; } = new List<TreeCrumb>();
    }

    /// <summary>A level of the tree: what is under a group or a node, a page at a time.</summary>
    public sealed class TreeLevel
    {
        public TreeParent Parent { get; set; }
        public List<TreeNode> Items { get; set; } = new List<TreeNode>();
        public string NextCursor { get; set; }
    }

    public sealed class CategoryGroup
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public List<CategoryRef> Items { get; set; } = new List<CategoryRef>();
    }

    public sealed class CategoryGroups
    {
        public List<CategoryGroup> Groups { get; set; } = new List<CategoryGroup>();
    }

    public sealed class CategoryPage
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public string Description { get; set; } = "";
        public int LibraryCount { get; set; }
        public int? RequestCount { get; set; }
        /// <summary>"shows" or "movies" when the category is one kind (no All / Shows / Movies switch).</summary>
        public string Only { get; set; }
        public List<CategoryRef> Narrow { get; set; } = new List<CategoryRef>();
        public List<TitleCard> Items { get; set; } = new List<TitleCard>();
        public string NextCursor { get; set; }
        public List<RequestSuggestion> ToRequest { get; set; } = new List<RequestSuggestion>();
    }

    public static class CategoryText
    {
        /// <summary>A category page's line under a poster: "Series · 2024", "Film · 2023".</summary>
        public static string KindYear(TitleCard t)
        {
            var parts = new List<string>();
            if (t.Kind == "show") parts.Add("Series");
            else if (t.Kind == "movie") parts.Add("Film");
            if (t.Year != null) parts.Add(t.Year.Value.ToString(CultureInfo.InvariantCulture));
            return string.Join(" · ", parts);
        }

        /// <summary>"1.2K" for 1,234.</summary>
        public static string ShortCount(int n)
        {
            if (n < 1000) return n.ToString(CultureInfo.InvariantCulture);
            var k = n / 1000.0;
            return k >= 10
                ? Math.Round(k, MidpointRounding.AwayFromZero).ToString("0", CultureInfo.InvariantCulture) + "K"
                : (Math.Round(k * 10, MidpointRounding.AwayFromZero) / 10.0).ToString("0.0", CultureInfo.InvariantCulture) + "K";
        }

        /// <summary>"Heist. 6,311 in your library, 7,122 more you can ask for." (the design's wording)</summary>
        public static string PageLine(CategoryPage p)
        {
            var asks = p.RequestCount ?? 0;
            var more = asks > 0 && p.ToRequest.Count > 0 ? ", " + asks.ToString("N0", CultureInfo.InvariantCulture) + " more you can ask for" : "";
            return ((p.Description ?? "") + " " + p.LibraryCount.ToString("N0", CultureInfo.InvariantCulture) + " in your library" + more + ".").Trim();
        }
    }

    /// <summary>The sort choices on a category page (id, label).</summary>
    public static class CategorySorts
    {
        public static readonly KeyValuePair<string, string>[] All =
        {
            new KeyValuePair<string, string>("best", "Best rated"),
            new KeyValuePair<string, string>("newest", "Newest"),
            new KeyValuePair<string, string>("added", "Recently added"),
            new KeyValuePair<string, string>("name", "A to Z"),
        };

        public static string Label(string id)
        {
            foreach (var s in All) if (s.Key == id) return s.Value;
            return All[0].Value;
        }
    }
}
