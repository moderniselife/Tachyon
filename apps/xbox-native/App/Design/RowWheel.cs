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
            sv.LosingFocus -= OnLosingFocus;
            if (!(bool)e.NewValue) return;
            sv.LosingFocus += OnLosingFocus;
            sv.PointerWheelChanged += OnWheel;
            Ui.OnBringIntoView(sv, OnBringIntoView);
        }

        const double Peek = 96;

        /// <summary>Left and Right stop at a row's ends. They used to jump to whatever was nearest, a card in the row above or below.
        /// Something beside the row, on the same line, can still be reached.</summary>
        static void OnLosingFocus(UIElement sender, LosingFocusEventArgs e)
        {
            if (e.Direction != FocusNavigationDirection.Left && e.Direction != FocusNavigationDirection.Right) return;
            var sv = (ScrollViewer)sender;
            if (!(e.NewFocusedElement is FrameworkElement next)) return;
            for (DependencyObject up = next; up != null; up = Windows.UI.Xaml.Media.VisualTreeHelper.GetParent(up))
                if (ReferenceEquals(up, sv)) return;
            var middle = next.TransformToVisual(sv).TransformPoint(new Windows.Foundation.Point(0, next.ActualHeight / 2)).Y;
            if (middle < 0 || middle > sv.ActualHeight) e.Cancel = true;
        }

        static void OnBringIntoView(ScrollViewer sv, BringIntoViewRequestedEventArgs e)
        {
            if (ReferenceEquals(e.TargetElement, sv.Content)) return;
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
