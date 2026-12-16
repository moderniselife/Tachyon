using System;

namespace Tachyon.Core.Design
{
    /// <summary>
    /// How dark the layer over art must be for white text on it to stay readable (WCAG 4.5:1).
    /// Ported from ArtContrast.kt (Android). White text needs the light behind it at or under about
    /// 0.18 relative luminance; a layer of alpha a over art of luminance L leaves L * (1 - a).
    /// Dark art gets a light touch, bright (white) art a heavy one.
    /// </summary>
    public static class ArtContrast
    {
        public const double Min = 0.35;
        public const double Max = 0.88;
        const double Target = 0.16;

        public static double ScrimFor(double luminance)
        {
            if (luminance <= Target) return Min;
            return Clamp(1.0 - Target / luminance, Min, Max);
        }

        /// <summary>Relative luminance (sRGB, WCAG) of one 0xRRGGBB pixel.</summary>
        public static double Luminance(int rgb)
        {
            return 0.2126 * Channel((rgb >> 16) & 0xFF) + 0.7152 * Channel((rgb >> 8) & 0xFF) + 0.0722 * Channel(rgb & 0xFF);
        }

        static double Channel(int v)
        {
            double c = v / 255.0;
            return c <= 0.03928 ? c / 12.92 : Math.Pow((c + 0.055) / 1.055, 2.4);
        }

        /// <summary>The brighter of the average and the 75th percentile: a bright patch under text counts.</summary>
        public static double Of(int[] pixels)
        {
            if (pixels == null || pixels.Length == 0) return 0;
            var ls = new double[pixels.Length];
            double sum = 0;
            for (int i = 0; i < pixels.Length; i++) { ls[i] = Luminance(pixels[i]); sum += ls[i]; }
            Array.Sort(ls);
            return Math.Max(sum / ls.Length, ls[(ls.Length * 3) / 4]);
        }

        /// <summary>WCAG contrast ratio between two relative luminances.</summary>
        public static double Ratio(double a, double b)
        {
            double hi = Math.Max(a, b), lo = Math.Min(a, b);
            return (hi + 0.05) / (lo + 0.05);
        }

        static double Clamp(double v, double lo, double hi) => v < lo ? lo : (v > hi ? hi : v);
    }
}
