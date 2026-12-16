using System;
using Microsoft.Graphics.Canvas.Effects;
using Windows.UI.Composition;
using Windows.UI.ViewManagement;

namespace Tachyon.XboxNative.Design
{
    /// <summary>
    /// Win2D blur brushes. Anything that fails (no backdrop support, a driver without it, high contrast)
    /// returns null and the caller draws a plain translucent fill instead.
    /// </summary>
    internal static class Blur
    {
        static bool failed;

        public static bool Allowed
        {
            get
            {
                if (failed) return false;
                try { return !new AccessibilitySettings().HighContrast; }
                catch (Exception) { return false; }
            }
        }

        /// <summary>Blurs what is drawn behind the element (the ambient art, the page): "backdrop".</summary>
        public static CompositionBrush Backdrop(Compositor c, float amount)
        {
            if (!Allowed) return null;
            try
            {
                var effect = new GaussianBlurEffect
                {
                    Name = "Blur",
                    BlurAmount = amount,
                    BorderMode = EffectBorderMode.Hard,
                    Source = new CompositionEffectSourceParameter("backdrop"),
                };
                var brush = c.CreateEffectFactory(effect).CreateBrush();
                brush.SetSourceParameter("backdrop", c.CreateBackdropBrush());
                return brush;
            }
            catch (Exception)
            {
                failed = true;
                return null;
            }
        }

        /// <summary>Blurs a picture (a surface brush).</summary>
        public static CompositionBrush Of(Compositor c, CompositionBrush source, float amount)
        {
            if (!Allowed) return null;
            try
            {
                var effect = new GaussianBlurEffect
                {
                    Name = "Blur",
                    BlurAmount = amount,
                    BorderMode = EffectBorderMode.Hard,
                    Source = new CompositionEffectSourceParameter("image"),
                };
                var brush = c.CreateEffectFactory(effect).CreateBrush();
                brush.SetSourceParameter("image", source);
                return brush;
            }
            catch (Exception)
            {
                failed = true;
                return null;
            }
        }
    }
}
