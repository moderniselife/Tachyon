using System;
using System.Collections.Generic;
using System.Globalization;
using System.Text;

namespace Tachyon.Core.Diagnostics
{
    /// <summary>
    /// The steps of one playback, from the press on Play: when (seconds since the press), how much memory the app used, and what.
    /// The first steps are always kept (they say what was opened); a long session drops steps from the middle, never the last ones.
    /// </summary>
    public sealed class PlayTrail
    {
        const int KeepFirst = 30, KeepLast = 30;
        readonly DateTime start;
        readonly List<string> first = new List<string>();
        readonly Queue<string> last = new Queue<string>();
        int dropped;

        public PlayTrail(DateTime startUtc) { start = startUtc.ToUniversalTime(); }

        public void Add(string what, DateTime atUtc, string memory)
        {
            var line = "+" + (atUtc.ToUniversalTime() - start).TotalSeconds.ToString("0.00", CultureInfo.InvariantCulture) + "s "
                + (string.IsNullOrEmpty(memory) ? "" : "[" + memory + "] ") + OneLine(what);
            if (first.Count < KeepFirst) { first.Add(line); return; }
            last.Enqueue(line);
            if (last.Count > KeepLast) { last.Dequeue(); dropped++; }
        }

        /// <summary>The whole trail; starts with the word PlayBreadcrumb.WasPlaying looks for.</summary>
        public string Text
        {
            get
            {
                var b = new StringBuilder(PlayBreadcrumb.Prefix).Append(" since ").Append(start.ToString("yyyy-MM-ddTHH:mm:ssZ"));
                foreach (var l in first) b.Append('\n').Append(l);
                if (dropped > 0) b.Append("\n(").Append(dropped).Append(" steps left out)");
                foreach (var l in last) b.Append('\n').Append(l);
                return b.ToString();
            }
        }

        /// <summary>The step added once the picture has been moving for a while: ending after it is not a crash on Play.</summary>
        public const string PlayingWell = "playing well";

        public static bool PlayedWell(string text) => (text ?? "").Contains(PlayingWell);

        /// <summary>The last steps of a saved trail, for the screen.</summary>
        public static string Tail(string text, int lines)
        {
            var all = (text ?? "").Split(new[] { '\n' }, StringSplitOptions.RemoveEmptyEntries);
            var from = Math.Max(0, all.Length - lines);
            return string.Join("\n", all, from, all.Length - from);
        }

        /// <summary>The last step of a saved trail: where the app was when it ended.</summary>
        public static string LastStep(string text)
        {
            var lines = (text ?? "").Split(new[] { '\n' }, StringSplitOptions.RemoveEmptyEntries);
            return lines.Length == 0 ? "" : lines[lines.Length - 1].Trim();
        }

        static string OneLine(string s)
        {
            s = (s ?? "").Replace("\r", " ").Replace("\n", " ").Trim();
            return s.Length > 400 ? s.Substring(0, 400) : s;
        }
    }
}
