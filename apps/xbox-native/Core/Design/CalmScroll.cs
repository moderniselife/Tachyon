namespace Tachyon.Core.Design
{
    /// <summary>
    /// How far a list scrolls to show the focused item: not at all while it sits inside a comfortable
    /// zone (a margin fraction in from each edge), else just enough to bring it back in. Ported from
    /// CalmScroll.kt. A sideways move inside an on-screen row never moves the page (its answer is 0),
    /// so the page doesn't bounce up and down.
    /// </summary>
    public static class CalmScroll
    {
        public const double DefaultMargin = 0.12;

        /// <param name="offset">Item start inside the viewport (negative: above it).</param>
        /// <param name="size">Item size along the axis.</param>
        /// <param name="containerSize">Viewport size along the axis.</param>
        /// <returns>The distance to scroll; positive moves content forward (towards later items).</returns>
        public static double Distance(double offset, double size, double containerSize, double margin = DefaultMargin)
        {
            double m = containerSize * margin;
            double lead = offset - m;
            double trail = offset + size - (containerSize - m);
            if (size > containerSize - 2 * m) return (offset < 0 || offset > containerSize - m) ? lead : 0;
            if (lead < 0) return lead;
            if (trail > 0) return trail;
            return 0;
        }
    }
}
