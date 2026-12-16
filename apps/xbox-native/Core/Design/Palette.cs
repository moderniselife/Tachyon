using System;
using System.Globalization;

namespace Tachyon.Core.Design
{
    /// <summary>Colour helpers for the design tokens (docs/design.md, Theme.kt).</summary>
    public static class Palette
    {
        /// <summary>The accent a person may pick; the first is the default.</summary>
        public static readonly string[] Accents = { "#A8B8FF", "#7FE3CC", "#FFC48A", "#FF9CCB" };
        public static string DefaultAccent => Accents[0];

        /// <summary>Parses "#RRGGBB", "RRGGBB" or "#AARRGGBB" into 0xAARRGGBB. False when it isn't a colour.</summary>
        public static bool TryParse(string hex, out uint argb)
        {
            argb = 0;
            if (string.IsNullOrWhiteSpace(hex)) return false;
            var s = hex.Trim().TrimStart('#');
            if (s.Length != 6 && s.Length != 8) return false;
            if (!uint.TryParse(s, NumberStyles.HexNumber, CultureInfo.InvariantCulture, out var v)) return false;
            argb = s.Length == 6 ? 0xFF000000u | v : v;
            return true;
        }

        /// <summary>The colour, or the fallback when the text is missing or not a colour.</summary>
        public static uint ParseOr(string hex, uint fallback) => TryParse(hex, out var v) ? v : fallback;

        /// <summary>A saved accent if it is one of the offered ones (any case), else the default.</summary>
        public static string NormaliseAccent(string hex)
        {
            if (!string.IsNullOrWhiteSpace(hex))
            {
                var h = "#" + hex.Trim().TrimStart('#');
                foreach (var a in Accents)
                    if (string.Equals(a, h, StringComparison.OrdinalIgnoreCase)) return a;
            }
            return DefaultAccent;
        }

        /// <summary>Linear blend of two 0xAARRGGBB colours (t = 0 gives a, 1 gives b).</summary>
        public static uint Lerp(uint a, uint b, double t)
        {
            if (t < 0) t = 0; else if (t > 1) t = 1;
            uint Ch(int shift) => (uint)Math.Round(((a >> shift) & 0xFF) * (1 - t) + ((b >> shift) & 0xFF) * t) & 0xFF;
            return (Ch(24) << 24) | (Ch(16) << 16) | (Ch(8) << 8) | Ch(0);
        }

        /// <summary>The status colour of a title badge ("binge-ready", ...), or null for none.</summary>
        public static uint? Badge(string badge)
        {
            switch (badge)
            {
                case "binge-ready": return 0xFF60A5FA;
                case "new-episode": return 0xFFA78BFA;
                case "returning": return 0xFFFBBF24;
                case "new-series": return 0xFF4ADE80;
                case "ended": return 0xFF94A3B8;
                default: return null;
            }
        }

        /// <summary>The words on a badge, sentence case ("New episode"), or null for none.</summary>
        public static string BadgeLabel(string badge)
        {
            switch (badge)
            {
                case "binge-ready": return "Binge ready";
                case "new-episode": return "New episode";
                case "returning": return "Returning";
                case "new-series": return "New series";
                case "ended": return "Ended";
                default: return null;
            }
        }
    }
}
