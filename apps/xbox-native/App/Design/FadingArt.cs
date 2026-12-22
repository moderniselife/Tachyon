using System;
using System.Numerics;
using Windows.Foundation;
using Windows.UI;
using Windows.UI.Composition;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Hosting;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.Design
{
    /// <summary>
    /// The billboard's picture (docs/design.md, Hero): full width at full size, solid at the top and see-through over its bottom part, so it
    /// melts into the page's own wash with no edge. Its left side is darkened for the words over it, fading out the same way. The picture is shown as wide as the screen and cut at the bottom, never squashed.
    /// </summary>
    public sealed class FadingArt : Grid
    {
        readonly Border host = new Border();
        ContainerVisual layers;
        LoadedImageSurface surface;

        public FadingArt()
        {
            IsHitTestVisible = false;
            Children.Add(host);
            SizeChanged += (s, e) => { if (layers != null) layers.Size = new Vector2((float)ActualWidth, (float)ActualHeight); };
        }

        public void SetArt(string url)
        {
            if (string.IsNullOrEmpty(url) || !Uri.TryCreate(url, UriKind.Absolute, out var uri)) return;
            try
            {
                var compositor = ElementCompositionPreview.GetElementVisual(host).Compositor;
                var loading = LoadedImageSurface.StartLoadFromUri(uri);   // no size: every pixel the server sent
                surface = loading;
                loading.LoadCompleted += (s, e) =>
                {
                    if (!ReferenceEquals(loading, surface) || e.Status != LoadedImageSourceLoadStatus.Success) return;
                    var picture = compositor.CreateSurfaceBrush(loading);
                    picture.Stretch = CompositionStretch.UniformToFill;
                    picture.VerticalAlignmentRatio = 0.25f;   // faces sit in the upper part of a backdrop
                    var night = compositor.CreateLinearGradientBrush();
                    night.StartPoint = new Vector2(0, 0);
                    night.EndPoint = new Vector2(1, 0);
                    night.ColorStops.Add(compositor.CreateColorGradientStop(0f, Color.FromArgb(0xD9, 0x0B, 0x0C, 0x10)));
                    night.ColorStops.Add(compositor.CreateColorGradientStop(0.42f, Color.FromArgb(0xA6, 0x0B, 0x0C, 0x10)));
                    night.ColorStops.Add(compositor.CreateColorGradientStop(0.85f, Color.FromArgb(0, 0x0B, 0x0C, 0x10)));
                    layers = compositor.CreateContainerVisual();
                    layers.Size = new Vector2((float)ActualWidth, (float)ActualHeight);
                    layers.Children.InsertAtTop(Layer(compositor, picture, 0.5f, 0.8f, 0x59));
                    layers.Children.InsertAtTop(Layer(compositor, night, 0.7f, 0.9f, 0x80));
                    ElementCompositionPreview.SetElementChildVisual(host, layers);
                };
            }
            catch (Exception) { /* the page's wash stands in for it */ }
        }

        /// <summary>A full-size layer: solid down to <paramref name="solid"/>, then fading to nothing at the bottom edge.</summary>
        static SpriteVisual Layer(Compositor c, CompositionBrush brush, float solid, float mid, byte midAlpha)
        {
            var fade = c.CreateLinearGradientBrush();
            fade.StartPoint = new Vector2(0, 0);
            fade.EndPoint = new Vector2(0, 1);
            fade.ColorStops.Add(c.CreateColorGradientStop(solid, Colors.White));
            fade.ColorStops.Add(c.CreateColorGradientStop(mid, Color.FromArgb(midAlpha, 255, 255, 255)));
            fade.ColorStops.Add(c.CreateColorGradientStop(1f, Color.FromArgb(0, 255, 255, 255)));
            var masked = c.CreateMaskBrush();
            masked.Source = brush;
            masked.Mask = fade;
            var sprite = c.CreateSpriteVisual();
            sprite.Brush = masked;
            sprite.RelativeSizeAdjustment = Vector2.One;
            return sprite;
        }
    }
}
