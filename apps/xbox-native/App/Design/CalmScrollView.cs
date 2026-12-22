using Tachyon.Core.Design;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;

namespace Tachyon.XboxNative.Design
{
    /// <summary>
    /// Calm scrolling for a page's vertical ScrollViewer (CalmScroll.kt). When focus lands on an item
    /// that is already well inside the page nothing moves, so pressing left or right along a row never
    /// makes the page bounce up and down; otherwise it scrolls just enough (CalmScroll.Distance in
    /// Core, which has the tests). It moves at once: the system's own scroll animation takes about a third of a
    /// second and starts over with every press, which feels like the controller lagging. Switched on by PageScrollerStyle.
    /// </summary>
    public static class CalmScrollView
    {
        public static readonly DependencyProperty EnabledProperty =
            DependencyProperty.RegisterAttached("Enabled", typeof(bool), typeof(CalmScrollView), new PropertyMetadata(false, OnChanged));
        public static bool GetEnabled(DependencyObject d) => (bool)d.GetValue(EnabledProperty);
        public static void SetEnabled(DependencyObject d, bool v) => d.SetValue(EnabledProperty, v);

        /// <summary>On a row or a billboard: a control inside it brings all of it into view (the row's title too), not just itself.</summary>
        public static readonly DependencyProperty WholeProperty =
            DependencyProperty.RegisterAttached("Whole", typeof(bool), typeof(CalmScrollView), new PropertyMetadata(false));
        public static bool GetWhole(DependencyObject d) => (bool)d.GetValue(WholeProperty);
        public static void SetWhole(DependencyObject d, bool v) => d.SetValue(WholeProperty, v);

        static void OnChanged(DependencyObject d, DependencyPropertyChangedEventArgs e)
        {
            if (!(d is ScrollViewer sv)) return;
            sv.BringIntoViewRequested -= OnBringIntoView;
            if ((bool)e.NewValue) sv.BringIntoViewRequested += OnBringIntoView;
        }

        static void OnBringIntoView(UIElement sender, BringIntoViewRequestedEventArgs e)
        {
            var sv = (ScrollViewer)sender;
            if (e.TargetElement == null || sv.ViewportHeight <= 0 || ReferenceEquals(e.TargetElement, sv)) return;
            var rect = e.TargetElement.TransformToVisual(sv).TransformBounds(e.TargetRect);
            for (DependencyObject at = e.TargetElement; at != null && !ReferenceEquals(at, sv); at = Windows.UI.Xaml.Media.VisualTreeHelper.GetParent(at))
            {
                if (!GetWhole(at)) continue;
                var whole = (FrameworkElement)at;
                if (whole.ActualHeight < sv.ViewportHeight * (1 - 2 * CalmScroll.DefaultMargin))
                    rect = whole.TransformToVisual(sv).TransformBounds(new Windows.Foundation.Rect(0, 0, whole.ActualWidth, whole.ActualHeight));
                break;
            }
            var distance = CalmScroll.Distance(rect.Top, rect.Height, sv.ViewportHeight);
            e.Handled = true;
            if (distance == 0) return;
            var target = System.Math.Max(0, System.Math.Min(sv.ScrollableHeight, sv.VerticalOffset + distance));
            sv.ChangeView(null, target, null, true);
        }
    }
}
