// Just enough WebVTT to draw cues ourselves, moved in time without reloading the stream.
// Ported from apps/android .../util/WebVtt.kt.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;

namespace Tachyon.Core.Playback
{
    public struct Cue : IEquatable<Cue>
    {
        public long StartMs { get; }
        public long EndMs { get; }
        public string Text { get; }
        public Cue(long startMs, long endMs, string text) { StartMs = startMs; EndMs = endMs; Text = text; }
        public bool Equals(Cue o) => StartMs == o.StartMs && EndMs == o.EndMs && Text == o.Text;
        public override bool Equals(object obj) => obj is Cue && Equals((Cue)obj);
        public override int GetHashCode() => (StartMs.GetHashCode() * 31 + EndMs.GetHashCode()) * 31 + (Text ?? "").GetHashCode();
    }

    public static class WebVtt
    {
        static readonly Regex Timing = new Regex(@"^\s*((?:\d+:)?\d{1,2}:\d{2}[.,]\d{3})\s*-->\s*((?:\d+:)?\d{1,2}:\d{2}[.,]\d{3})", RegexOptions.Compiled);
        static readonly Regex Tag = new Regex("<[^>]*>", RegexOptions.Compiled);

        /// <summary>"1:02:03.004", "01:02.500" or "1:02,500" to milliseconds.</summary>
        public static long Time(string s)
        {
            var parts = s.Replace(',', '.').Split(':');
            long h = 0, m;
            string sec;
            if (parts.Length == 3) { h = long.Parse(parts[0], CultureInfo.InvariantCulture); m = long.Parse(parts[1], CultureInfo.InvariantCulture); sec = parts[2]; }
            else { m = long.Parse(parts[0], CultureInfo.InvariantCulture); sec = parts[1]; }
            var bits = sec.Split('.');
            var whole = long.Parse(bits[0], CultureInfo.InvariantCulture);
            var frac = bits.Length > 1 ? long.Parse(bits[1].PadRight(3, '0').Substring(0, 3), CultureInfo.InvariantCulture) : 0;
            return ((h * 60 + m) * 60 + whole) * 1000 + frac;
        }

        public static List<Cue> Parse(string text)
        {
            var cues = new List<Cue>();
            if (string.IsNullOrEmpty(text)) return cues;
            var lines = text.Replace("\r\n", "\n").Replace('\r', '\n').Split('\n');
            var i = 0;
            while (i < lines.Length)
            {
                var m = Timing.Match(lines[i]);
                if (!m.Success) { i++; continue; }
                var start = Time(m.Groups[1].Value);
                var end = Time(m.Groups[2].Value);
                i++;
                var body = new StringBuilder();
                while (i < lines.Length && !string.IsNullOrWhiteSpace(lines[i]))
                {
                    if (body.Length > 0) body.Append('\n');
                    body.Append(Tag.Replace(lines[i], "").Replace("&amp;", "&").Replace("&lt;", "<").Replace("&gt;", ">").Replace("&nbsp;", " "));
                    i++;
                }
                if (!string.IsNullOrWhiteSpace(body.ToString()) && end > start) cues.Add(new Cue(start, end, body.ToString()));
            }
            return cues.OrderBy(c => c.StartMs).ToList();   // stable
        }

        /// <summary>The cues showing at ms (two can overlap).</summary>
        public static List<Cue> At(IList<Cue> cues, long ms) => cues.Where(c => ms >= c.StartMs && ms < c.EndMs).ToList();

        /// <summary>The text to draw at ms, lines of overlapping cues joined; "" when none.</summary>
        public static string TextAt(IList<Cue> cues, long ms) => string.Join("\n", At(cues, ms).Select(c => c.Text));
    }
}
