using System;
using System.Net.Http;
using Windows.Data.Json;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Media.Imaging;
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
            if (e.Parameter is string err && err.Length > 0) ShowError(err);
            if (ServerStore.Url != null) LoadWall(ServerStore.Url);
        }

        void ShowError(string text)
        {
            Status.Text = text ?? "";
            StatusBox.Visibility = string.IsNullOrEmpty(text) ? Visibility.Collapsed : Visibility.Visible;
        }

        /// <summary>The server's posters behind the panel (GET /api/v1/auth/backdrop); nothing when it has none.</summary>
        async void LoadWall(string server)
        {
            try
            {
                string json;
                using (var http = new HttpClient { Timeout = TimeSpan.FromSeconds(6) })
                    json = await http.GetStringAsync(new Uri(server + "/api/v1/auth/backdrop"));
                if (!JsonObject.TryParse(json, out var o)) return;
                var list = o.GetNamedArray("posters", new JsonArray());
                if (list.Count == 0) return;
                const int columns = 10, rows = 4;
                Wall.ColumnDefinitions.Clear();
                Wall.Children.Clear();
                for (var c = 0; c < columns; c++)
                {
                    Wall.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                    var col = new StackPanel { Spacing = 26, Margin = new Thickness(0, c % 2 == 0 ? -120 : 40, 0, 0) };
                    for (var r = 0; r < rows; r++)
                    {
                        var url = list.GetStringAt((uint)((c * rows + r) * 7 % list.Count));
                        var img = new Image { Stretch = Stretch.UniformToFill, Source = new BitmapImage(new Uri(server + url + "?w=360")) };
                        col.Children.Add(new Border { CornerRadius = new CornerRadius(18), Child = img, Height = 260, Background = new SolidColorBrush(Windows.UI.Color.FromArgb(13, 255, 255, 255)) });
                    }
                    Grid.SetColumn(col, c);
                    Wall.Children.Add(col);
                }
            }
            catch (Exception ex)
            {
                AppLog.Write("no sign-in posters: " + ex.Message);
            }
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
                ShowError("That does not look like a server address.");
                return;
            }
            ConnectButton.IsEnabled = false;
            ShowError(null);
            ConnectLabel.Text = "Connecting…";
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
                ConnectLabel.Text = "Connect";
                ShowError("Couldn't reach " + server + ". Check that the server is on and this console is on the same network, then try again.");
                ConnectButton.IsEnabled = true;
            }
        }
    }
}
