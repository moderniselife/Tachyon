using System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.Design
{
    /// <summary>
    /// A titled row (Section in Components.kt). The row's title is its "See all": give it a
    /// TitleClicked handler and the title becomes a button with a small chevron, for a mouse. The D-pad passes it by (a stop
    /// between every two rows doubles the presses down a page); rows end in a "See all" card for that. Put the
    /// cards in a horizontal ScrollViewer (RowScrollerStyle) holding a StackPanel (RowStackStyle).
    /// </summary>
    public sealed class SectionRow : ContentControl
    {
        public static readonly DependencyProperty TitleProperty =
            DependencyProperty.Register(nameof(Title), typeof(string), typeof(SectionRow), new PropertyMetadata(""));
        public string Title { get => (string)GetValue(TitleProperty); set => SetValue(TitleProperty, value); }

        public event EventHandler TitleClicked;

        TextBlock text;
        Button button;

        public SectionRow()
        {
            Style = Ui.Resource<Style>("SectionRowStyle");
            CalmScrollView.SetWhole(this, true);
        }

        protected override void OnApplyTemplate()
        {
            base.OnApplyTemplate();
            text = GetTemplateChild("TitleText") as TextBlock;
            button = GetTemplateChild("TitleButton") as Button;
            if (button != null) button.Click += (s, e) => TitleClicked?.Invoke(this, EventArgs.Empty);
            UpdateTitleMode();
        }

        /// <summary>Call after adding or removing TitleClicked handlers (they are normally set once, in XAML or the constructor).</summary>
        public void UpdateTitleMode()
        {
            var link = TitleClicked != null;
            if (button != null) button.Visibility = link ? Visibility.Visible : Visibility.Collapsed;
            if (text != null) text.Visibility = link ? Visibility.Collapsed : Visibility.Visible;
        }

        protected override void OnContentChanged(object oldContent, object newContent)
        {
            base.OnContentChanged(oldContent, newContent);
            UpdateTitleMode();
        }
    }
}
