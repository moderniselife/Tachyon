using System;
using Tachyon.Core;
using Tachyon.XboxNative.Services;
using Windows.System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;

namespace Tachyon.XboxNative.SignIn
{
    /// <summary>"Connect to your server": the address of the Tachyon server (ported from Android's ConnectScreen).</summary>
    public sealed partial class ConnectPage : Page
    {
        readonly ConnectVm vm = new ConnectVm(AppSession.Api, AppSession.Store);

        public ConnectPage()
        {
            InitializeComponent();
            Hint.Text = "Type the address you open Tachyon at in a browser. A bare address like 192.168.1.20 uses port " + Urls.DefaultPort + ".";
            Example.Text = "e.g. 192.168.1.20 or http://tachyon.local:" + Urls.DefaultPort;
            Loaded += (s, e) => Address.Focus(FocusState.Programmatic);
        }

        void Refresh()
        {
            ErrorBox.Visibility = vm.Error == null ? Visibility.Collapsed : Visibility.Visible;
            ErrorText.Text = vm.Error ?? "";
            ConnectButton.Content = vm.Checking ? "Connecting..." : "Connect";
            ConnectButton.IsEnabled = !vm.Checking;
            ScanButton.Content = vm.Scanning ? "Scanning..." : "Find on network";
            ScanButton.IsEnabled = !vm.Scanning;
        }

        void OnAddressChanged(object sender, TextChangedEventArgs e)
        {
            vm.Input = Address.Text;
            if (vm.Error != null) { vm.Error = null; Refresh(); }
        }

        void OnAddressKeyDown(object sender, KeyRoutedEventArgs e)
        {
            if (e.Key == VirtualKey.Enter) { e.Handled = true; OnConnect(sender, null); }
        }

        async void OnConnect(object sender, RoutedEventArgs e)
        {
            vm.Input = Address.Text;
            var task = vm.ConnectAsync();
            Refresh();
            var ok = await task;
            Refresh();
            if (ok) AuthNav.Continue(Frame);
        }

        async void OnScan(object sender, RoutedEventArgs e)
        {
            var task = vm.ScanAsync();
            Refresh();
            await task;
            Refresh();
            FoundList.Children.Clear();
            FoundLabel.Visibility = vm.Found.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
            foreach (var url in vm.Found)
            {
                var b = new Button { Content = url.Replace("http://", ""), FontSize = 18 };
                var target = url;
                b.Click += (s, args) => { Address.Text = target; OnConnect(s, args); };
                FoundList.Children.Add(b);
            }
        }
    }
}
