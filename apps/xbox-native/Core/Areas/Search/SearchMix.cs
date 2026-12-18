using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text;

namespace Tachyon.Core
{
    /// <summary>One search result: a title the library has, or a TMDB match it doesn't (SearchEntry in Android's SearchMix.kt).</summary>
    public sealed class SearchEntry
    {
        public TitleCard Library { get; set; }
        public OutsideHit Outside { get; set; }

        public string Title => Library != null ? Library.Title : Outside.Title;

        /// <summary>The small label on the poster: play (in the library), request, or requested.</summary>
        public string Pill => Library != null ? "play" : Outside.Asked ? "requested" : "request";
    }

    /// <summary>Library and not-in-library results in one list, best match first (SearchMix in Android and TachyonKit).</summary>
    public static class SearchMix
    {
        /// <summary>Lowercase, no accents, no punctuation, single spaces.</summary>
        public static string Fold(string s)
        {
            if (string.IsNullOrEmpty(s)) return "";
            var d = s.Replace("&", " and ").Normalize(NormalizationForm.FormD);
            var sb = new StringBuilder();
            var space = true;
            foreach (var ch in d)
            {
                var cat = CharUnicodeInfo.GetUnicodeCategory(ch);
                if (cat == UnicodeCategory.NonSpacingMark) continue;
                if (char.IsLetterOrDigit(ch)) { sb.Append(char.ToLowerInvariant(ch)); space = false; }
                else if (!space) { sb.Append(' '); space = true; }
            }
            return sb.ToString().Trim();
        }

        /// <summary>0 exact title, 1 starts with the text, 2 contains it, 3 anything else.</summary>
        public static int Score(string query, string title)
        {
            var q = Fold(query);
            var t = Fold(title);
            if (q.Length == 0) return 3;
            if (t == q) return 0;
            if (t.StartsWith(q, StringComparison.Ordinal)) return 1;
            if (t.Contains(q)) return 2;
            return 3;
        }

        /// <summary>
        /// Films and shows: what the library found and what it doesn't have, ordered by how well the name matches the
        /// text; equal scores keep the library first, then the server's own order. A hit with a TitleId is the
        /// library's own and is left out here.
        /// </summary>
        public static List<SearchEntry> Titles(IEnumerable<TitleCard> library, IEnumerable<OutsideHit> outside, string query)
        {
            var all = library.Select(c => new SearchEntry { Library = c })
                .Concat((outside ?? Enumerable.Empty<OutsideHit>()).Where(h => h.TitleId == null).Select(h => new SearchEntry { Outside = h }))
                .ToList();
            return all.Select((e, i) => new { e, i, s = Score(query, e.Title) })
                .OrderBy(x => x.s).ThenBy(x => x.i)
                .Select(x => x.e).ToList();
        }
    }
}
