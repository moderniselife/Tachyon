using System;
using Tachyon.Core;
using Tachyon.XboxNative.Services;
using Windows.System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;

namespace Tachyon.XboxNative.SignIn
{
    /// <summary>Sign in, or create the first account of a new server (ported from Android's LoginScreen).</summary>
    public sealed partial class LoginPage : Page
    {
        readonly AuthVm vm = new AuthVm(AppSession.Api, AppSession.Store);
        readonly string server = AppSession.Store.Current.ServerUrl ?? "";

        public LoginPage()
        {
            InitializeComponent();
            Loaded += OnLoaded;
            Unloaded += (s, e) => { pairing?.Cancel(); pairing = null; };
        }

        System.Threading.CancellationTokenSource pairing;

        /// <summary>"Sign in with your phone": the code and its QR code show; a phone's yes signs this console in.</summary>
        async void StartPairing()
        {
            if (pairing != null || Setup) return;
            pairing = new System.Threading.CancellationTokenSource();
            var mine = pairing;
            try
            {
                var login = await PairTv.RunAsync(AppSession.Api, server, ShowPairCode, mine.Token);
                if (mine.IsCancellationRequested) return;
                AppSession.Store.SetLogin(login);
                AuthNav.Continue(Frame);
            }
            catch (Exception)
            {
                // cancelled (the page closed) or the server can't make codes: the typed sign-in is still there
                if (!mine.IsCancellationRequested) PairPanel.Visibility = Visibility.Collapsed;
            }
        }

        string pairCode;

        void OnEmailOpen(object sender, RoutedEventArgs e)
        {
            EmailOpen.Visibility = Visibility.Collapsed;
            EmailForm.Visibility = Visibility.Visible;
            EmailBox.Focus(FocusState.Programmatic);
        }

        void OnEmailKeyDown(object sender, KeyRoutedEventArgs e)
        {
            if (e.Key == VirtualKey.Enter) { e.Handled = true; OnEmailSend(sender, null); }
        }

        async void OnEmailSend(object sender, RoutedEventArgs e)
        {
            if (!EmailBox.Text.Contains("@")) { EmailNote.Text = "Type your email address."; return; }
            EmailSend.IsEnabled = false;
            try
            {
                await AppSession.Api.PostEmailLinkAsync(server, EmailBox.Text, pairCode);
                EmailNote.Text = "If that email has an account, a link is on its way. Open it on your phone and this TV signs in.";
            }
            catch (ApiException ex) { EmailNote.Text = ex.Status == 429 ? "Too many tries. Wait a few minutes and try again." : ex.Message; }
            catch (Exception) { EmailNote.Text = "Could not reach the server. Check the connection and try again."; }
            EmailSend.IsEnabled = true;
        }

        static Canvas QrCanvas(string text)
        {
            var m = QrMatrix.Encode(text);
            var canvas = new Canvas { Width = m.Length, Height = m.Length };
            var black = new Windows.UI.Xaml.Media.SolidColorBrush(Windows.UI.Colors.Black);
            for (var y = 0; y < m.Length; y++)
                for (var x = 0; x < m.Length; x++)
                    if (m[y][x])
                    {
                        var r = new Windows.UI.Xaml.Shapes.Rectangle { Width = 1.02, Height = 1.02, Fill = black };
                        Canvas.SetLeft(r, x); Canvas.SetTop(r, y);
                        canvas.Children.Add(r);
                    }
            return canvas;
        }

        string relayUrl;

        void ShowPairCode(string code)
        {
            pairCode = code;
            var _ = Dispatcher.RunAsync(Windows.UI.Core.CoreDispatcherPriority.Normal, () =>
            {
                PairQr.Child = QrCanvas(PairTv.Link(server, code));
                // a second code, for a phone with no Tachyon app: the sign-in relay's page, where the email is typed
                if (relayUrl != null) { RelayQr.Child = QrCanvas(PairTv.RelayLink(relayUrl, code)); RelayPanel.Visibility = Visibility.Visible; }
                PairCode.Text = code;
                PairPanel.Visibility = Visibility.Visible;
            });
        }

        async void OnLoaded(object sender, RoutedEventArgs e)
        {
            Username.Focus(FocusState.Programmatic);
            Refresh();
            var load = vm.LoadAsync();
            var posters = await vm.BackdropAsync(server);
            AuthNav.FillPosterWall(Wall, posters);
            await load;
            Refresh();
            relayUrl = Setup ? null : await AppSession.Api.EmailRelayUrlAsync(server);
            StartPairing();
            if (!Setup && await AppSession.Api.EmailEnabledAsync(server)) EmailPanel.Visibility = Visibility.Visible;
        }

        bool Setup => vm.NeedsSetup == true;

        void Refresh()
        {
            Heading.Text = Setup ? "Create your account" : "Sign in";
            Subtitle.Text = Setup
                ? "First run: this becomes the admin account for " + server + "."
                : "to " + server.Replace("http://", "").Replace("https://", "");
            Forgot.Visibility = Setup ? Visibility.Collapsed : Visibility.Visible;
            var code = vm.NeedsCode && !Setup ? Visibility.Visible : Visibility.Collapsed;
            CodeHint.Visibility = code;
            Code.Visibility = code;
            ErrorBox.Visibility = vm.Error == null ? Visibility.Collapsed : Visibility.Visible;
            ErrorText.Text = vm.Error ?? "";
            SubmitButton.Content = vm.Busy ? "Please wait..." : Setup ? "Create account" : "Sign in";
            SubmitButton.IsEnabled = !vm.Busy && vm.NeedsSetup != null;
        }

        void OnUsernameChanged(object sender, TextChangedEventArgs e)
        {
            // another account may not use two-step sign-in
            if (vm.NeedsCode) { vm.NeedsCode = false; Code.Text = ""; Refresh(); }
        }

        void OnFieldKeyDown(object sender, KeyRoutedEventArgs e)
        {
            if (e.Key == VirtualKey.Enter) { e.Handled = true; OnSubmit(sender, null); }
        }

        async void OnSubmit(object sender, RoutedEventArgs e)
        {
            var wasAskingForCode = vm.NeedsCode;
            var task = vm.SubmitAsync(Username.Text, Password.Password, Code.Text);
            Refresh();
            var ok = await task;
            Refresh();
            if (ok) { AuthNav.Continue(Frame); return; }
            if (vm.NeedsCode && !wasAskingForCode) Code.Focus(FocusState.Programmatic);
        }

        void OnChangeServer(object sender, RoutedEventArgs e)
        {
            AppSession.Store.ClearServer();
            AuthNav.Continue(Frame);
        }
    }
}
