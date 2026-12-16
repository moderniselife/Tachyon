using System;
using Windows.Foundation;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.Home
{
    /// <summary>
    /// Lays children out left to right and wraps to a new line when the line is full (Compose's FlowRow): the
    /// category sheet's chips and a category page's posters. D-pad focus finds its way by position.
    /// </summary>
    public sealed class FlowPanel : Panel
    {
        double hGap = 8, vGap = 8;

        public double HorizontalGap { get => hGap; set { hGap = value; InvalidateMeasure(); } }
        public double VerticalGap { get => vGap; set { vGap = value; InvalidateMeasure(); } }

        protected override Size MeasureOverride(Size available)
        {
            var maxWidth = double.IsInfinity(available.Width) ? double.PositiveInfinity : available.Width;
            double x = 0, y = 0, lineHeight = 0, widest = 0;
            foreach (var child in Children)
            {
                child.Measure(new Size(maxWidth, double.PositiveInfinity));
                var size = child.DesiredSize;
                if (x > 0 && x + size.Width > maxWidth + 0.5)
                {
                    y += lineHeight + vGap;
                    x = 0; lineHeight = 0;
                }
                x += size.Width + hGap;
                widest = Math.Max(widest, x - hGap);
                lineHeight = Math.Max(lineHeight, size.Height);
            }
            return new Size(double.IsInfinity(maxWidth) ? widest : Math.Min(maxWidth, Math.Max(widest, 0)), y + lineHeight);
        }

        protected override Size ArrangeOverride(Size finalSize)
        {
            double x = 0, y = 0, lineHeight = 0;
            foreach (var child in Children)
            {
                var size = child.DesiredSize;
                if (x > 0 && x + size.Width > finalSize.Width + 0.5)
                {
                    y += lineHeight + vGap;
                    x = 0; lineHeight = 0;
                }
                child.Arrange(new Rect(x, y, size.Width, size.Height));
                x += size.Width + hGap;
                lineHeight = Math.Max(lineHeight, size.Height);
            }
            return new Size(finalSize.Width, y + lineHeight);
        }
    }
}
