using System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.Design
{
    /// <summary>
    /// A plain sentence about what went wrong and, when there is something to retry, a "Try again"
    /// button (ErrorView in Components.kt). The button shows once <see cref="Retry"/> has a handler;
    /// <see cref="FocusRetry"/> puts focus on it.
    /// </summary>
    public sealed partial class ErrorView : UserControl
    {
        public static readonly DependencyProperty MessageProperty =
            DependencyProperty.Register(nameof(Message), typeof(string), typeof(ErrorView), new PropertyMetadata("", (d, e) => ((ErrorView)d).MessageText.Text = (string)e.NewValue ?? ""));

        public string Message { get => (string)GetValue(MessageProperty); set => SetValue(MessageProperty, value); }

        EventHandler retry;
        public event EventHandler Retry
        {
            add { retry += value; RetryButton.Visibility = Visibility.Visible; }
            remove { retry -= value; if (retry == null) RetryButton.Visibility = Visibility.Collapsed; }
        }

        public ErrorView() => InitializeComponent();

        public bool FocusRetry() => RetryButton.Focus(FocusState.Programmatic);

        void OnRetry(object sender, RoutedEventArgs e) => retry?.Invoke(this, EventArgs.Empty);
    }
}
