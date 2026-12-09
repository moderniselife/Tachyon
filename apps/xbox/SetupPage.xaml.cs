using System;
using System.Net.Http;
using Windows.System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.Xbox
{
    public sealed partial class SetupPage : Page
    {
        public SetupPage()
        {
            InitializeComponent();
            Loaded += (s, e) => Address.Focus(FocusState.Programmatic);
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            Address.Text = ServerStore.Url ?? "";
            if (e.Parameter is string err && err.Length > 0) Status.Text = err;
        }

        void Address_KeyDown(object sender, KeyRoutedEventArgs e)
        {
            if (e.Key == VirtualKey.Enter) Connect_Click(sender, null);
        }

        async void Connect_Click(object sender, RoutedEventArgs e)
        {
            var server = ServerStore.Normalize(Address.Text);
            if (server == null)
            {
                Status.Text = "That does not look like a server address.";
                return;
            }
            ConnectButton.IsEnabled = false;
            Status.Text = "";
            Message.Text = "Connecting to " + server + "...";
            try
            {
                using (var http = new HttpClient { Timeout = TimeSpan.FromSeconds(8) })
                using (var res = await http.GetAsync(new Uri(server + "/")))
                {
                    // Any HTTP answer means a server is there; the web UI shows sign-in itself.
                }
                ServerStore.Url = server;
                Frame.Navigate(typeof(MainPage));
            }
            catch (Exception)
            {
                Message.Text = "Enter the address of your Tachyon server.";
                Status.Text = "Could not reach " + server + ". Check the address and that the server is running on your network.";
                ConnectButton.IsEnabled = true;
            }
        }
    }
}
