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
    /// Core, which has the tests). Switched on by PageScrollerStyle.
    /// </summary>
    public static class CalmScrollView
    {
        public static readonly DependencyProperty EnabledProperty =
            DependencyProperty.RegisterAttached("Enabled", typeof(bool), typeof(CalmScrollView), new PropertyMetadata(false, OnChanged));
        public static bool GetEnabled(DependencyObject d) => (bool)d.GetValue(EnabledProperty);
        public static void SetEnabled(DependencyObject d, bool v) => d.SetValue(EnabledProperty, v);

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
            var distance = CalmScroll.Distance(rect.Top, rect.Height, sv.ViewportHeight);
            e.Handled = true;
            if (distance == 0) return;
            var target = System.Math.Max(0, System.Math.Min(sv.ScrollableHeight, sv.VerticalOffset + distance));
            sv.ChangeView(null, target, null, !Ui.Motion);
        }
    }
}
