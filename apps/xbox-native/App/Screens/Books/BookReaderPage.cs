using System;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.BookScreens
{
    /// <summary>
    /// Reads an ebook or comic in the web reader (Android does the same: ReaderWebScreen in MediaScreens.kt; there is no reader of
    /// its own on any app). The session goes in the address's fragment, which the web app takes and clears and which never reaches a
    /// server. Only the person's own server may be shown here: a link to anywhere else is refused. The parameter is the book id.
    /// </summary>
    public sealed partial class BookReaderPage : Page
    {
        readonly WebView web = new WebView { DefaultBackgroundColor = Windows.UI.Colors.Black };
        readonly Button close = new Button
        {
            Style = (Style)Application.Current.Resources["TButtonStyle"], Content = "Close", HorizontalAlignment = HorizontalAlignment.Right,
            VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(0, 24, 48, 0), Opacity = 0.85,
        };
        readonly Grid failed = new Grid { Background = new SolidColorBrush(Windows.UI.Colors.Black), Visibility = Visibility.Collapsed };
        readonly TextBlock failedText = new TextBlock { FontSize = 30, TextWrapping = TextWrapping.Wrap, MaxWidth = 900, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        string host;

        public BookReaderPage()
        {
            NavigationCacheMode = NavigationCacheMode.Disabled;
            failedText.Foreground = (Brush)Application.Current.Resources["Ink2Brush"];
            failed.Children.Add(failedText);
            var root = new Grid { Background = new SolidColorBrush(Windows.UI.Colors.Black) };
            root.Children.Add(web);
            root.Children.Add(failed);
            root.Children.Add(close);
            Content = root;
            close.Click += (s, e) => Leave();
            web.NavigationStarting += OnStarting;
            web.NavigationFailed += (s, e) => Fail("The reader could not be opened. Check that the server is reachable and try again.");
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            ShellPage.Current?.SetBarVisible(false);
            var s = AppSession.Store.Current;
            var id = e.Parameter as string;
            if (string.IsNullOrEmpty(id) || string.IsNullOrEmpty(s.ServerUrl)) { Fail("That book can't be opened."); return; }
            var url = BookLogic.ReaderUrl(s.ServerUrl, id, s.Token, s.ProfileId ?? (s.Profile == null ? null : s.Profile.Id));
            if (!Uri.TryCreate(url, UriKind.Absolute, out var uri)) { Fail("That book can't be opened."); return; }
            host = new Uri(s.ServerUrl).Authority;
            web.Navigate(uri);
            var idle = Dispatcher.RunIdleAsync(a => web.Focus(FocusState.Programmatic));
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            web.NavigationStarting -= OnStarting;
            try { web.NavigateToString(""); } catch (Exception) { }
        }

        // the session token may only ever go to the person's own server
        void OnStarting(WebView sender, WebViewNavigationStartingEventArgs args)
        {
            if (args.Uri == null || host == null) return;
            if (!string.Equals(args.Uri.Authority, host, StringComparison.OrdinalIgnoreCase)) args.Cancel = true;
        }

        void Fail(string message)
        {
            failedText.Text = message;
            failed.Visibility = Visibility.Visible;
            close.Focus(FocusState.Programmatic);
        }

        void Leave()
        {
            if (!ShellPage.Current.GoBack()) ShellPage.Current.GoTop(RouteTable.Home);
        }
    }
}
