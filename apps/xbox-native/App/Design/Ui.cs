using System;
using System.Numerics;
using Tachyon.Core.Design;
using Windows.UI;
using Windows.UI.Composition;
using Windows.UI.ViewManagement;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Hosting;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.Design
{
    /// <summary>Small helpers the design controls share.</summary>
    internal static class Ui
    {
        public static Color Color(uint argb) =>
            Windows.UI.Color.FromArgb((byte)(argb >> 24), (byte)(argb >> 16), (byte)(argb >> 8), (byte)argb);

        public static SolidColorBrush Brush(uint argb) => new SolidColorBrush(Color(argb));

        public static T Resource<T>(string key) where T : class => Application.Current.Resources[key] as T;

        /// <summary>False when the person has turned animations off: movement becomes an instant change.</summary>
        public static bool Motion
        {
            get
            {
                try { return new UISettings().AnimationsEnabled; }
                catch (Exception) { return true; }
            }
        }

        public static CubicBezierEasingFunction Ease(Compositor c) =>
            c.CreateCubicBezierEasingFunction(new Vector2(0.2f, 0.8f), new Vector2(0.2f, 1f));

        /// <summary>The controller's Menu button, a right click or Shift+F10 on an element (or anything in it).</summary>
        public static void OnMenu(UIElement el, Action open) => el.ContextRequested += (s, e) => { e.Handled = true; open(); };

        /// <summary>
        /// Calls <paramref name="handler"/> when something inside a scroller asks to be scrolled to. It listens on the scroller's content:
        /// the scroller's own inner part answers the request before it reaches the ScrollViewer itself, so a handler there never ran.
        /// </summary>
        public static void OnBringIntoView(Windows.UI.Xaml.Controls.ScrollViewer sv, Action<Windows.UI.Xaml.Controls.ScrollViewer, BringIntoViewRequestedEventArgs> handler)
        {
            UIElement listening = null;
            Windows.Foundation.TypedEventHandler<UIElement, BringIntoViewRequestedEventArgs> on = (s, e) => handler(sv, e);
            void Listen()
            {
                if (ReferenceEquals(listening, sv.Content)) return;
                if (listening != null) listening.BringIntoViewRequested -= on;
                listening = sv.Content as UIElement;
                if (listening != null) listening.BringIntoViewRequested += on;
            }
            sv.RegisterPropertyChangedCallback(Windows.UI.Xaml.Controls.ContentControl.ContentProperty, (s, p) => Listen());
            Listen();
        }

        /// <summary>Fades an element's composition opacity (160 ms, the design's ease-out).</summary>
        public static void Fade(UIElement el, float to, int ms = 160)
        {
            var visual = ElementCompositionPreview.GetElementVisual(el);
            if (!Motion || ms <= 0) { visual.Opacity = to; return; }
            var a = visual.Compositor.CreateScalarKeyFrameAnimation();
            a.InsertKeyFrame(1f, to, Ease(visual.Compositor));
            a.Duration = TimeSpan.FromMilliseconds(ms);
            visual.StartAnimation("Opacity", a);
        }
    }

    /// <summary>Run-time theme choices.</summary>
    public static class Theme
    {
        /// <summary>The current accent, as "#RRGGBB".</summary>
        public static string Accent { get; private set; } = Palette.DefaultAccent;

        /// <summary>Recolours the accent (progress, spinner, selected chips). Unknown colours fall back to the default.</summary>
        public static void SetAccent(string hex)
        {
            Accent = Palette.NormaliseAccent(hex);
            Palette.TryParse(Accent, out var argb);
            var rgb = argb & 0x00FFFFFFu;
            Set("AccentBrush", 0xFF000000u | rgb);
            Set("AccentSoftBrush", 0x47000000u | rgb);   // 28 %
            Set("AccentFaintBrush", 0x38000000u | rgb);  // 22 %
        }

        static void Set(string key, uint argb)
        {
            if (Application.Current.Resources[key] is SolidColorBrush b) b.Color = Ui.Color(argb);
        }
    }
}
