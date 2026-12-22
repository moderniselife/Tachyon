using System;
using Windows.Devices.Input;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.Design
{
    /// <summary>
    /// The focus outline: a 3 px white edge 5 px outside the focused control, there on the very next frame. Nothing grows, shrinks or
    /// fades: with a controller every press moves the focus, so any animation on it reads as input lag. Switch it on with
    /// FocusLift.Enabled (the styles in Theme.xaml do). The outline is the element named "FocusOutline" in the control's template
    /// (Margin -8, BorderThickness 3). With the mouse, hovering shows the outline faintly and turns the pointer into a hand; a click
    /// shows no outline of its own: it appears only for D-pad, gamepad and keyboard focus.
    /// </summary>
    public static class FocusLift
    {
        public static readonly DependencyProperty EnabledProperty =
            DependencyProperty.RegisterAttached("Enabled", typeof(bool), typeof(FocusLift), new PropertyMetadata(false, OnEnabledChanged));
        public static bool GetEnabled(DependencyObject d) => (bool)d.GetValue(EnabledProperty);
        public static void SetEnabled(DependencyObject d, bool v) => d.SetValue(EnabledProperty, v);

        static void OnEnabledChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
        {
            if (!(d is Control c)) return;
            c.GotFocus -= OnGotFocus; c.LostFocus -= OnLostFocus;
            c.BringIntoViewRequested -= OnBringIntoView;
            c.PointerEntered -= OnPointerEntered; c.PointerExited -= OnPointerExited;
            if (!(bool)e.NewValue) return;
            c.GotFocus += OnGotFocus; c.LostFocus += OnLostFocus;
            c.BringIntoViewRequested += OnBringIntoView;
            c.PointerEntered += OnPointerEntered; c.PointerExited += OnPointerExited;
        }

        /// <summary>Lists and grids too: whatever scrolls to a focused control jumps to it instead of gliding.</summary>
        static void OnBringIntoView(UIElement sender, BringIntoViewRequestedEventArgs e) => e.AnimationDesired = false;

        static void OnGotFocus(object sender, RoutedEventArgs e)
        {
            var c = (Control)sender;
            if (c.FocusState == FocusState.Unfocused) return;
            if (c.FocusState != FocusState.Pointer) Ring(c, 1);
        }

        static void OnLostFocus(object sender, RoutedEventArgs e)
        {
            var c = (Control)sender;
            // focus moved to something inside the control: still focused
            if (c.FocusState != FocusState.Unfocused) return;
            Ring(c, 0);
        }

        static void OnPointerEntered(object sender, PointerRoutedEventArgs e)
        {
            var c = (Control)sender;
            if (e.Pointer.PointerDeviceType != PointerDeviceType.Mouse || !c.IsEnabled) return;
            PcCursor(true);   // a hand over anything that can be clicked (PC only)
            if (c.FocusState != FocusState.Unfocused) return;
            Ring(c, 0.5);    // hover shows the outline faintly, so a mouse user sees what a click will pick
        }

        static void OnPointerExited(object sender, PointerRoutedEventArgs e)
        {
            var c = (Control)sender;
            if (e.Pointer.PointerDeviceType != PointerDeviceType.Mouse) return;
            PcCursor(false);
            if (c.FocusState != FocusState.Unfocused) return;
            Ring(c, 0);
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

        static void Ring(FrameworkElement el, double opacity)
        {
            var ring = FindOutline(el);
            if (ring != null) ring.Opacity = opacity;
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
