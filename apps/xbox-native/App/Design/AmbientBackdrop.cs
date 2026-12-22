using System;
using System.Numerics;
using Windows.Foundation;
using Windows.UI.Composition;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Hosting;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Shapes;

namespace Tachyon.XboxNative.Design
{
    /// <summary>
    /// The full-screen ambient layer (AmbientBackdrop in Glass.kt): the current art scaled 120 %,
    /// blurred, at 55 % under a night scrim, so each screen takes its mood from what you are looking
    /// at. Screens publish their art with ShellPage.SetAmbient. Without blur support it stays plain night.
    /// </summary>
    public sealed class AmbientBackdrop : Grid
    {
        readonly Border host = new Border();
        SpriteVisual sprite;
        LoadedImageSurface surface;
        string url;

        public AmbientBackdrop()
        {
            IsHitTestVisible = false;
            Background = Ui.Resource<Brush>("GroundBrush");
            Children.Add(host);
            var scrim = new LinearGradientBrush { StartPoint = new Point(0, 0), EndPoint = new Point(0, 1) };
            scrim.GradientStops.Add(new GradientStop { Color = Ui.Color(0x330B0C10), Offset = 0 });
            scrim.GradientStops.Add(new GradientStop { Color = Ui.Color(0xEB0B0C10), Offset = 1 });
            Children.Add(new Rectangle { Fill = scrim });
            SizeChanged += (s, e) => Resize();
        }

        public void SetArt(string artUrl)
        {
            if (artUrl == url) return;
            url = artUrl;
            if (string.IsNullOrEmpty(artUrl) || !Uri.TryCreate(artUrl, UriKind.Absolute, out var uri)) { Clear(); return; }
            try
            {
                var compositor = ElementCompositionPreview.GetElementVisual(host).Compositor;
                var loading = LoadedImageSurface.StartLoadFromUri(uri, new Size(640, 360));
                loading.LoadCompleted += (s, e) =>
                {
                    // a newer picture was asked for meanwhile
                    if (!ReferenceEquals(loading, surface) || e.Status != LoadedImageSourceLoadStatus.Success) return;
                    var picture = compositor.CreateSurfaceBrush(loading);
                    picture.Stretch = CompositionStretch.UniformToFill;
                    var blurred = Blur.Of(compositor, picture, 40f);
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
                    fade.InsertKeyFrame(1f, 0.55f, Ui.Ease(compositor));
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
            sprite.Scale = new Vector3(1.2f, 1.2f, 1f);
        }
    }
}
