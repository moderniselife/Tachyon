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
            if ((bool)e.NewValue) sv.PointerWheelChanged += OnWheel;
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
