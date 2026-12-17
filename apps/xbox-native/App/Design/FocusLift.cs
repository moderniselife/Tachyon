using System;
using System.Numerics;
using Windows.Devices.Input;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Hosting;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.Design
{
    /// <summary>
    /// The TV focus (Theme.kt focusRing, docs/design.md): the focused control springs up to 1.08 and a
    /// 3 px white outline fades in 5 px outside it. Switch it on with FocusLift.Enabled (the styles in
    /// Theme.xaml do). The outline is the element named "FocusOutline" in the control's template
    /// (Margin -8, BorderThickness 3). With the mouse, hovering lifts a little, shows the outline faintly and turns the pointer into a hand; a click shows no
    /// outline of its own: it appears only for D-pad, gamepad and keyboard focus. With animations turned off
    /// in Windows the change is instant.
    /// </summary>
    public static class FocusLift
    {
        public static readonly DependencyProperty EnabledProperty =
            DependencyProperty.RegisterAttached("Enabled", typeof(bool), typeof(FocusLift), new PropertyMetadata(false, OnEnabledChanged));
        public static bool GetEnabled(DependencyObject d) => (bool)d.GetValue(EnabledProperty);
        public static void SetEnabled(DependencyObject d, bool v) => d.SetValue(EnabledProperty, v);

        /// <summary>How big the focused control gets (1.08 on a TV).</summary>
        public static readonly DependencyProperty GrowProperty =
            DependencyProperty.RegisterAttached("Grow", typeof(double), typeof(FocusLift), new PropertyMetadata(1.08));
        public static double GetGrow(DependencyObject d) => (double)d.GetValue(GrowProperty);
        public static void SetGrow(DependencyObject d, double v) => d.SetValue(GrowProperty, v);

        static void OnEnabledChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
        {
            if (!(d is Control c)) return;
            c.GotFocus -= OnGotFocus; c.LostFocus -= OnLostFocus;
            c.PointerEntered -= OnPointerEntered; c.PointerExited -= OnPointerExited;
            c.SizeChanged -= OnSizeChanged;
            if (!(bool)e.NewValue) return;
            c.GotFocus += OnGotFocus; c.LostFocus += OnLostFocus;
            c.PointerEntered += OnPointerEntered; c.PointerExited += OnPointerExited;
            c.SizeChanged += OnSizeChanged;
        }

        static void OnGotFocus(object sender, RoutedEventArgs e)
        {
            var c = (Control)sender;
            if (c.FocusState == FocusState.Unfocused) return;
            Scale(c, (float)GetGrow(c));
            if (c.FocusState != FocusState.Pointer) Ring(c, 1f);
        }

        static void OnLostFocus(object sender, RoutedEventArgs e)
        {
            var c = (Control)sender;
            // focus moved to something inside the control: still focused
            if (c.FocusState != FocusState.Unfocused) return;
            Ring(c, 0f);
            Scale(c, 1f);
        }

        static void OnPointerEntered(object sender, PointerRoutedEventArgs e)
        {
            var c = (Control)sender;
            if (e.Pointer.PointerDeviceType != PointerDeviceType.Mouse || !c.IsEnabled) return;
            PcCursor(true);   // a hand over anything that can be clicked (PC only)
            if (c.FocusState != FocusState.Unfocused) return;
            Scale(c, 1f + ((float)GetGrow(c) - 1f) / 2f);
            Ring(c, 0.5f);    // hover shows the outline faintly, so a mouse user sees what a click will pick
        }

        static void OnPointerExited(object sender, PointerRoutedEventArgs e)
        {
            var c = (Control)sender;
            if (e.Pointer.PointerDeviceType != PointerDeviceType.Mouse) return;
            PcCursor(false);
            if (c.FocusState != FocusState.Unfocused) return;
            Scale(c, 1f);
            Ring(c, 0f);
        }

        /// <summary>The pointer turns into a hand over a control and back to an arrow off it. Not on a console (no pointer there).</summary>
        static void PcCursor(bool hand)
        {
            if (Shell.PcInput.IsXbox) return;
            try
            {
                var window = Windows.UI.Core.CoreWindow.GetForCurrentThread();
                if (window != null) window.PointerCursor = new Windows.UI.Core.CoreCursor(hand ? Windows.UI.Core.CoreCursorType.Hand : Windows.UI.Core.CoreCursorType.Arrow, 0);
            }
            catch (Exception) { /* no cursor to change */ }
        }

        static void OnSizeChanged(object sender, SizeChangedEventArgs e)
        {
            var c = (FrameworkElement)sender;
            ElementCompositionPreview.GetElementVisual(c).CenterPoint = new Vector3((float)e.NewSize.Width / 2f, (float)e.NewSize.Height / 2f, 0f);
        }

        /// <summary>A spring like Android's (damping 0.72, stiffness 380: about a 320 ms period).</summary>
        static void Scale(FrameworkElement el, float s)
        {
            var visual = ElementCompositionPreview.GetElementVisual(el);
            visual.CenterPoint = new Vector3((float)el.ActualWidth / 2f, (float)el.ActualHeight / 2f, 0f);
            var target = new Vector3(s, s, 1f);
            if (!Ui.Motion) { visual.Scale = target; return; }
            var spring = visual.Compositor.CreateSpringVector3Animation();
            spring.FinalValue = target;
            spring.DampingRatio = 0.72f;
            spring.Period = TimeSpan.FromMilliseconds(320);
            visual.StartAnimation("Scale", spring);
        }

        static void Ring(FrameworkElement el, float opacity)
        {
            var ring = FindOutline(el);
            if (ring != null) Ui.Fade(ring, opacity);
        }

        static FrameworkElement FindOutline(DependencyObject root)
        {
            int n = VisualTreeHelper.GetChildrenCount(root);
            for (int i = 0; i < n; i++)
            {
                var child = VisualTreeHelper.GetChild(root, i);
                if (child is FrameworkElement fe && fe.Name == "FocusOutline") return fe;
                var found = FindOutline(child);
                if (found != null) return found;
            }
            return null;
        }
    }
}
