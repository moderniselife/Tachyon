using System.Numerics;
using Windows.UI.Composition;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Hosting;

namespace Tachyon.XboxNative.Design
{
    /// <summary>
    /// Frosted glass (Glass.kt, docs/design.md): the one material, for what floats. It blurs what is
    /// behind it (Win2D, 24) under 62 % night, with a hairline edge. Where the blur can't run it is
    /// plain night at 94 %. Everything that merely sits on the page is not glass.
    /// </summary>
    public class GlassPanel : ContentControl
    {
        Border blurHost;
        Border tint;
        SpriteVisual sprite;

        /// <summary>Set before it is shown: no blur, just the plain dark fill.</summary>
        public bool Plain { get; set; }

        public GlassPanel()
        {
            Style = Ui.Resource<Style>("GlassPanelStyle");
        }

        protected override void OnApplyTemplate()
        {
            base.OnApplyTemplate();
            blurHost = GetTemplateChild("BlurHost") as Border;
            tint = GetTemplateChild("Tint") as Border;
            if (blurHost == null || tint == null) return;
            blurHost.SizeChanged += (s, e) => { if (sprite != null) sprite.Size = new Vector2((float)e.NewSize.Width, (float)e.NewSize.Height); };
            RoundedClip.Apply(blurHost, CornerRadius.TopLeft);

            var compositor = ElementCompositionPreview.GetElementVisual(blurHost).Compositor;
            var brush = Plain ? null : Blur.Backdrop(compositor, 24f);
            if (brush == null)
            {
                tint.Background = Ui.Brush(0xF0121319); // plain translucent night
                return;
            }
            sprite = compositor.CreateSpriteVisual();
            sprite.Brush = brush;
            sprite.Size = new Vector2((float)blurHost.ActualWidth, (float)blurHost.ActualHeight);
            ElementCompositionPreview.SetElementChildVisual(blurHost, sprite);
        }
    }
}
