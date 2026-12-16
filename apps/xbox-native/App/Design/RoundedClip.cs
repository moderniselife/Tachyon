using System.Numerics;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Hosting;

namespace Tachyon.XboxNative.Design
{
    /// <summary>Clips an element (and what it holds) to rounded corners; a Border's corners do not clip its children.</summary>
    internal static class RoundedClip
    {
        public static void Apply(FrameworkElement el, double radius)
        {
            void Update()
            {
                if (el.ActualWidth <= 0 || el.ActualHeight <= 0) return;
                var visual = ElementCompositionPreview.GetElementVisual(el);
                var c = visual.Compositor;
                var g = c.CreateRoundedRectangleGeometry();
                g.Size = new Vector2((float)el.ActualWidth, (float)el.ActualHeight);
                g.CornerRadius = new Vector2((float)radius, (float)radius);
                visual.Clip = c.CreateGeometricClip(g);
            }
            el.SizeChanged += (s, e) => Update();
            Update();
        }
    }
}
