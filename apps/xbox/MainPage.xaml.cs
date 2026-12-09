using System;
using Windows.Data.Json;
using Windows.UI.Core;
using Windows.System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.Xbox
{
    /// <summary>Hosts the Tachyon TV web UI; a native full-screen player takes over for playback.</summary>
    public sealed partial class MainPage : Page
    {
        NativePlayer _player;
        bool _menuOpen;

        public MainPage()
        {
            InitializeComponent();
            Loaded += OnLoaded;
            Unloaded += (s, e) => Window.Current.CoreWindow.Dispatcher.AcceleratorKeyActivated -= OnKey;
        }

        async void OnLoaded(object sender, RoutedEventArgs e)
        {
            Window.Current.CoreWindow.Dispatcher.AcceleratorKeyActivated += OnKey;
            _player = new NativePlayer(Player, Post, () => Web.Focus(FocusState.Programmatic));
            try
            {
                await Web.EnsureCoreWebView2Async();
            }
            catch (Exception ex)
            {
                Frame.Navigate(typeof(SetupPage), "The web view is unavailable on this console: " + ex.Message);
                return;
            }
            var core = Web.CoreWebView2;
            await core.AddScriptToExecuteOnDocumentCreatedAsync(HostScript.OnDocumentCreated);
            core.WebMessageReceived += (s, a) => OnWebMessage(a.WebMessageAsJson);
            core.NavigationCompleted += (s, a) =>
            {
                if (!a.IsSuccess && a.WebErrorStatus != Microsoft.Web.WebView2.Core.CoreWebView2WebErrorStatus.OperationCanceled)
                    Frame.Navigate(typeof(SetupPage), "Could not load " + ServerStore.Url + ". Check the address and your network.");
            };
            Web.Source = ServerStore.TvUri(ServerStore.Url);
            Web.Focus(FocusState.Programmatic);
        }

        void OnWebMessage(string json)
        {
            if (!JsonObject.TryParse(json, out var msg) || msg.GetNamedString("tachyon", "") != "v1") return;
            switch (msg.GetNamedString("type", ""))
            {
                case "play": _player.Play(msg); break;
                case "stop": _player.Stop(false); break;
                case "pause": _player.Pause(); break;
                case "resume": _player.Resume(); break;
                case "seek": _player.Seek(msg.GetNamedNumber("positionMs", 0)); break;
            }
        }

        /// <summary>Host to web: one envelope, JSON.</summary>
        void Post(JsonObject evt)
        {
            evt["tachyon"] = JsonValue.CreateStringValue("v1");
            Web.CoreWebView2?.PostWebMessageAsJson(evt.Stringify());
        }

        // Gamepad buttons arrive here whichever element has focus.
        async void OnKey(CoreDispatcher sender, AcceleratorKeyEventArgs args)
        {
            if (args.EventType != CoreAcceleratorKeyEventType.KeyDown || args.KeyStatus.WasKeyDown) return;
            switch (args.VirtualKey)
            {
                case VirtualKey.GamepadB:
                case VirtualKey.GoBack:
                    args.Handled = true;
                    if (_menuOpen) return;
                    if (_player.IsOpen) _player.Stop(true);
                    else if (Web.CoreWebView2 != null) await Web.CoreWebView2.ExecuteScriptAsync(HostScript.Back);
                    break;
                case VirtualKey.GamepadView:
                    args.Handled = true;
                    if (!_player.IsOpen) Web.Reload();
                    break;
                case VirtualKey.GamepadMenu:
                    args.Handled = true;
                    if (!_player.IsOpen && !_menuOpen) await ShowMenu();
                    break;
            }
        }

        async System.Threading.Tasks.Task ShowMenu()
        {
            _menuOpen = true;
            var dialog = new ContentDialog
            {
                Title = "Tachyon",
                Content = "Connected to " + ServerStore.Url,
                PrimaryButtonText = "Change server",
                SecondaryButtonText = "Reload",
                CloseButtonText = "Close",
                DefaultButton = ContentDialogButton.Close,
            };
            var result = await dialog.ShowAsync();
            _menuOpen = false;
            if (result == ContentDialogResult.Primary) Frame.Navigate(typeof(SetupPage));
            else if (result == ContentDialogResult.Secondary) Web.Reload();
            else Web.Focus(FocusState.Programmatic);
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            _player?.Stop(false);
        }
    }
}
