using System;
using System.Diagnostics;
using Tachyon.Core;
using Tachyon.XboxNative.Services;
using Windows.UI.Xaml;

namespace Tachyon.XboxNative.Home
{
    /// <summary>
    /// Notes how long a recommendation card was at least half on screen and how long it held focus, and reports it when the
    /// card leaves (Modifier.impression in Android's ImpressionTracking.kt). The totals go to <see cref="ImpressionLog"/>,
    /// which <see cref="Start"/>'s timer sends to the server every 20 seconds.
    /// </summary>
    static class ImpressionTracker
    {
        static readonly Stopwatch Clock = Stopwatch.StartNew();
        static DispatcherTimer sender;
        static bool sending;

        static long Now() => Clock.ElapsedMilliseconds + 1;

        public static void Attach(FrameworkElement card, TitleCard title, string surface, int slot)
        {
            if (surface == null || card == null) return;
            var timer = new ImpressionTimer(Now);
            var id = ImpressionLog.ImpressionId(title);

            card.EffectiveViewportChanged += (s, e) =>
            {
                var v = e.EffectiveViewport;
                double w = card.ActualWidth, h = card.ActualHeight;
                var iw = Math.Max(0, Math.Min(v.Right, w) - Math.Max(v.Left, 0));
                var ih = Math.Max(0, Math.Min(v.Bottom, h) - Math.Max(v.Top, 0));
                timer.SetVisible(ImpressionTimer.IsHalfVisible(w, h, iw, ih));
            };
            card.Loaded += (s, e) => timer.SetVisible(OnScreen(card));
            card.GotFocus += (s, e) => timer.SetFocused(true);
            card.LostFocus += (s, e) => timer.SetFocused(false);
            card.Unloaded += (s, e) =>
            {
                timer.Finish(out var visible, out var focus);
                ImpressionLog.Shared.Record(id, surface, slot, visible, focus);
            };
        }

        /// <summary>At least half of the card inside the window right now.</summary>
        static bool OnScreen(FrameworkElement card)
        {
            try
            {
                var window = Window.Current;
                if (window == null || card.ActualWidth <= 0) return false;
                var box = card.TransformToVisual(window.Content).TransformBounds(new Windows.Foundation.Rect(0, 0, card.ActualWidth, card.ActualHeight));
                var b = window.Bounds;
                var iw = Math.Max(0, Math.Min(box.Right, b.Width) - Math.Max(box.Left, 0));
                var ih = Math.Max(0, Math.Min(box.Bottom, b.Height) - Math.Max(box.Top, 0));
                return ImpressionTimer.IsHalfVisible(box.Width, box.Height, iw, ih);
            }
            catch (Exception)
            {
                return false;
            }
        }

        /// <summary>Starts sending what the rows showed every 20 seconds (once; later calls do nothing).</summary>
        public static void Start()
        {
            if (sender != null) return;
            sender = new DispatcherTimer { Interval = TimeSpan.FromSeconds(20) };
            sender.Tick += async (s, e) =>
            {
                if (sending) return;
                var body = ImpressionLog.Shared.Take();
                if (body == null) return;
                sending = true;
                try { await AppSession.Api.ReportImpressionsAsync(body); }
                catch (Exception) { /* a batch that doesn't arrive is simply lost, as on Android */ }
                finally { sending = false; }
            };
            sender.Start();
        }
    }
}
