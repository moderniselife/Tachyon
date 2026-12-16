using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Tachyon.Core
{
    /// <summary>The rules New &amp; Hot's screen follows (NewHot.kt and NewHotForYou.kt in Android).</summary>
    public static class NewHotLogic
    {
        public const int ForYouDays = 7;
        public const int ComingSoonDays = 60;

        static readonly string[] Prefixes =
        {
            "Top 10 shows on ", "Top 10 films on ", "Popular shows on ", "Popular films on ", "Popular on ",
        };

        /// <summary>Charts of one service share a key: the service, or the chart's own id.</summary>
        public static string ServiceKey(Chart c) => c.Service ?? c.Id;

        /// <summary>"Netflix" from "Top 10 shows on Netflix in Ireland".</summary>
        public static string ServiceName(Chart c)
        {
            if (c.Service == null) return c.Name;
            var name = c.Name ?? "";
            foreach (var p in Prefixes)
                if (name.StartsWith(p, StringComparison.Ordinal)) { name = name.Substring(p.Length); break; }
            var at = name.IndexOf(" in ", StringComparison.Ordinal);
            return at >= 0 ? name.Substring(0, at) : name;
        }

        /// <summary>The charts that have something in them.</summary>
        public static List<Chart> Filled(ChartsResponse data) =>
            (data?.Charts ?? new List<Chart>()).Where(c => c.Items != null && c.Items.Count > 0).ToList();

        /// <summary>One chip per service, in the order the server lists them: key and label.</summary>
        public static List<KeyValuePair<string, string>> Services(IEnumerable<Chart> filled)
        {
            var list = new List<KeyValuePair<string, string>>();
            foreach (var c in filled)
            {
                var key = ServiceKey(c);
                if (list.All(s => s.Key != key)) list.Add(new KeyValuePair<string, string>(key, ServiceName(c)));
            }
            return list;
        }

        public static List<Chart> OfService(IEnumerable<Chart> filled, string service) =>
            filled.Where(c => ServiceKey(c) == service).ToList();

        /// <summary>The chart shown for a service: its Films or Shows one, else the first.</summary>
        public static Chart Pick(IEnumerable<Chart> ofService, bool films)
        {
            var list = ofService.ToList();
            var suffix = films ? "-films" : "-shows";
            return list.FirstOrDefault(c => c.Id.EndsWith(suffix, StringComparison.Ordinal)) ?? list.FirstOrDefault();
        }

        /// <summary>The line above the "like it, and already here" row.</summary>
        public static string RelatedTitle(Chart c) =>
            "Because " + (c.Items.Count > 0 ? c.Items[0].Title : "it") + " is #1: like it, and already here";

        /// <summary>"THU" and "18" for a YYYY-MM-DD date; two empty strings when it isn't one.</summary>
        public static string[] DayParts(string date, CultureInfo culture = null)
        {
            culture = culture ?? CultureInfo.CurrentCulture;
            if (!DateTime.TryParseExact(date ?? "", "yyyy-MM-dd", CultureInfo.InvariantCulture, DateTimeStyles.None, out var d))
                return new[] { "", "" };
            var dow = culture.DateTimeFormat.GetAbbreviatedDayName(d.DayOfWeek).ToUpper(culture);
            return new[] { dow, d.Day.ToString(CultureInfo.InvariantCulture) };
        }

        /// <summary>How a Top 10 entry stands: the label for its status.</summary>
        public static string TopStatusLabel(string status)
        {
            switch (status)
            {
                case "library": return "In your library";
                case "requested": return "Requested";
                default: return "Not here";
            }
        }

        /// <summary>"library" and "requested" get a colour; the rest stay quiet (ready, accent, muted).</summary>
        public static string TopStatusTone(string status)
        {
            switch (status)
            {
                case "library": return "ready";
                case "requested": return "accent";
                default: return "muted";
            }
        }

        /// <summary>What a Coming entry shows in place of its button once done: null when it still has a button.</summary>
        public static string ComingDoneLabel(NewHotComing c, bool done)
        {
            if (c.Action == "listed" || (c.Action == "remind" && done)) return "On My List";
            if (c.Action == "requested" || (c.Action == "request" && done)) return "Requested";
            return null;
        }

        /// <summary>The button label of an entry that can still be acted on: null when there is nothing to do.</summary>
        public static string ComingButtonLabel(NewHotComing c, bool done)
        {
            if (ComingDoneLabel(c, done) != null) return null;
            if (c.Action == "remind") return "Remind me";
            if (c.Action == "request") return "Request";
            return null;
        }

        /// <summary>The Top 10's first four, or all of them.</summary>
        public static List<NewHotTopEntry> Shown(NewHotTopList top, bool all) =>
            top == null ? new List<NewHotTopEntry>() : (all ? top.Items : top.Items.Take(4)).ToList();
    }
}
