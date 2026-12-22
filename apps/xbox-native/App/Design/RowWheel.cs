using System;
using Tachyon.Core.Design;
using Windows.Devices.Input;
using Windows.System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;

namespace Tachyon.XboxNative.Design
{
    /// <summary>
    /// The mouse wheel on a row that scrolls sideways (RowScrollerStyle switches it on). Hold Shift while turning the wheel, or tilt it, and the
    /// row moves; the plain wheel still scrolls the page the row is on. A controller is not affected: this only reacts to a mouse.
    /// The rule is PcInputLogic.RowWheelDelta in Core (tested).
    /// It also makes the row jump to a focused card that is off its edge at once, with room for the next one to show, instead of the
    /// system's slow glide (see CalmScrollView).
    /// </summary>
    public static class RowWheel
    {
        public static readonly DependencyProperty EnabledProperty =
            DependencyProperty.RegisterAttached("Enabled", typeof(bool), typeof(RowWheel), new PropertyMetadata(false, OnChanged));
        public static bool GetEnabled(DependencyObject d) => (bool)d.GetValue(EnabledProperty);
        public static void SetEnabled(DependencyObject d, bool v) => d.SetValue(EnabledProperty, v);

        static void OnChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
        {
            if (!(d is ScrollViewer sv)) return;
            sv.PointerWheelChanged -= OnWheel;
            sv.BringIntoViewRequested -= OnBringIntoView;
            if (!(bool)e.NewValue) return;
            sv.PointerWheelChanged += OnWheel;
            sv.BringIntoViewRequested += OnBringIntoView;
        }

        const double Peek = 96;

        static void OnBringIntoView(UIElement sender, BringIntoViewRequestedEventArgs e)
        {
            if (ReferenceEquals(e.TargetElement, sender)) return;
            e.AnimationDesired = false;
            var r = e.TargetRect;
            e.TargetRect = new Windows.Foundation.Rect(r.X - Peek, r.Y, r.Width + Peek * 2, r.Height);
        }

        static void OnWheel(object sender, PointerRoutedEventArgs e)
        {
            var sv = (ScrollViewer)sender;
            if (e.Pointer.PointerDeviceType != PointerDeviceType.Mouse || sv.ScrollableWidth <= 0) return;
            var props = e.GetCurrentPoint(sv).Properties;
            var shift = (e.KeyModifiers & VirtualKeyModifiers.Shift) != 0;
            var delta = PcInputLogic.RowWheelDelta(props.MouseWheelDelta, shift, props.IsHorizontalMouseWheel);
            if (delta == 0) return;
            var target = Math.Max(0, Math.Min(sv.ScrollableWidth, sv.HorizontalOffset + delta));
            sv.ChangeView(target, null, null, true);
            e.Handled = true;
        }
    }
}
