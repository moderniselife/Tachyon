using System;
using System.Numerics;
using Tachyon.XboxNative.Design;
using Windows.Foundation;
using Windows.UI.Composition;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Hosting;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Shapes;

namespace Tachyon.XboxNative.Titles
{
    /// <summary>
    /// What a title page sits on (TitleBody on Android TV): the artwork fills the screen, lightly blurred (14 dp, so 28 px
    /// here), under a scrim of night that keeps white text readable. Without blur support the scrim sits on plain night.
    /// </summary>
    public sealed class TitleBackdrop : Grid
    {
        readonly Border host = new Border();
        readonly Rectangle scrim = new Rectangle { Fill = Ui.Brush(0xFF0B0C10), Opacity = 0.8 };
        SpriteVisual sprite;
        LoadedImageSurface surface;
        string url;

        public TitleBackdrop()
        {
            IsHitTestVisible = false;
            Background = Ui.Resource<Brush>("GroundBrush");
            Children.Add(host);
            Children.Add(scrim);
            SizeChanged += (s, e) => Resize();
        }

        /// <summary>How dark the layer over the art is, 0 to 1 (Android picks it from the art's own brightness).</summary>
        public double Scrim { get => scrim.Opacity; set => scrim.Opacity = Math.Max(0, Math.Min(1, value)); }

        public void SetArt(string artUrl)
        {
            if (artUrl == url) return;
            url = artUrl;
            if (string.IsNullOrEmpty(artUrl) || !Uri.TryCreate(artUrl, UriKind.Absolute, out var uri)) { Clear(); return; }
            try
            {
                var compositor = ElementCompositionPreview.GetElementVisual(host).Compositor;
                var loading = LoadedImageSurface.StartLoadFromUri(uri, new Size(1280, 720));
                loading.LoadCompleted += (s, e) =>
                {
                    if (!ReferenceEquals(loading, surface) || e.Status != LoadedImageSourceLoadStatus.Success) return;
                    var picture = compositor.CreateSurfaceBrush(loading);
                    picture.Stretch = CompositionStretch.UniformToFill;
                    var blurred = Blur.Of(compositor, picture, 28f);
                    if (blurred == null) { Clear(); return; }
                    if (sprite == null)
                    {
                        sprite = compositor.CreateSpriteVisual();
                        ElementCompositionPreview.SetElementChildVisual(host, sprite);
                    }
                    sprite.Brush = blurred;
                    sprite.Opacity = 0f;
                    Resize();
                    var fade = compositor.CreateScalarKeyFrameAnimation();
                    fade.InsertKeyFrame(1f, 1f, Ui.Ease(compositor));
                    fade.Duration = TimeSpan.FromMilliseconds(Ui.Motion ? 240 : 1);
                    sprite.StartAnimation("Opacity", fade);
                };
                surface = loading;
            }
            catch (Exception)
            {
                Clear();
            }
        }

        void Clear()
        {
            surface = null;
            if (sprite != null) sprite.Brush = null;
        }

        void Resize()
        {
            if (sprite == null) return;
            sprite.Size = new Vector2((float)ActualWidth, (float)ActualHeight);
            sprite.CenterPoint = new Vector3((float)ActualWidth / 2f, (float)ActualHeight / 2f, 0f);
            // a little larger than the screen: the blur's edges are hard and would show as a dark rim
            sprite.Scale = new Vector3(1.06f, 1.06f, 1f);
        }
    }
}
