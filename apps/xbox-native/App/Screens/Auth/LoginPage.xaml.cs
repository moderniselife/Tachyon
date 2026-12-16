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
