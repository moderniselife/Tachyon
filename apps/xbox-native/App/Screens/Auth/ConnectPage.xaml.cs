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
            vm.Browse = ServerBrowser.BrowseAsync;
            Hint.Text = "Pick your server if it is listed, or type the address you open Tachyon at in a browser. A bare address like 192.168.1.20 uses port " + Urls.DefaultPort + ".";
            Example.Text = "e.g. 192.168.1.20 or http://tachyon.local:" + Urls.DefaultPort;
            Loaded += (s, e) => { ServersButton.Visibility = AppSession.Store.OtherServers.Count > 0 ? Visibility.Visible : Visibility.Collapsed; Address.Focus(FocusState.Programmatic); Scan(); };
        }

        void Refresh()
        {
            ErrorBox.Visibility = vm.Error == null ? Visibility.Collapsed : Visibility.Visible;
            ErrorText.Text = vm.Error ?? "";
            ConnectButton.Content = vm.Checking ? "Connecting..." : "Connect";
            ConnectButton.IsEnabled = !vm.Checking;
            ScanButton.Content = vm.Scanning ? "Looking..." : "Search again";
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

        async void OnServers(object sender, RoutedEventArgs e)
        {
            if (await ServersDialog.RunAsync()) AuthNav.Continue(Frame);
        }

        async void OnInvite(object sender, RoutedEventArgs e)
        {
            if (await JoinDialog.RunAsync()) AuthNav.Continue(Frame);
        }

        async void OnScan(object sender, RoutedEventArgs e)
        {
            Scan();
        }

        /// <summary>Looks for servers on the network; the list fills (by name) as they answer.</summary>
        async void Scan()
        {
            FoundList.Children.Clear();
            vm.PropertyChanged -= OnVmChanged;
            vm.PropertyChanged += OnVmChanged;
            try
            {
                var task = vm.ScanAsync();
                Refresh();
                await task;
            }
            catch (Exception)
            {
                // Looking is a convenience: whatever the network or the console says, the typed address still works.
            }
            Refresh();
            ShowFound();
        }

        void OnVmChanged(object sender, System.ComponentModel.PropertyChangedEventArgs e)
        {
            if (e.PropertyName == nameof(ConnectVm.Found)) _ = Dispatcher.RunAsync(Windows.UI.Core.CoreDispatcherPriority.Normal, ShowFound);
        }

        void ShowFound()
        {
            FoundList.Children.Clear();
            FoundLabel.Visibility = vm.Found.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
            foreach (var server in vm.Found)
            {
                var b = new Button { Content = server.Name + "  \u00B7  " + server.Url.Replace("http://", ""), FontSize = 20, MinHeight = 48 };
                var target = server.Url;
                b.Click += (s, args) => { Address.Text = target; OnConnect(s, args); };
                FoundList.Children.Add(b);
            }
        }
    }
}
