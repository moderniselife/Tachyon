using System;
using Windows.Data.Json;
using Windows.UI.Core;
using Windows.System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.Xbox
{
    /// <summary>Hosts the Tachyon web UI (the TV layout on Xbox); a native full-screen player takes over for playback.</summary>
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
            // Nothing here may crash the app: a failure is logged in full and the setup screen says why.
            try
            {
                await Start();
            }
            catch (Exception ex)
            {
                AppLog.Write("start failed: " + ex);
                Frame?.Navigate(typeof(SetupPage), "Tachyon couldn't start: " + ex.Message);
            }
        }

        async System.Threading.Tasks.Task Start()
        {
            Window.Current.CoreWindow.Dispatcher.AcceleratorKeyActivated += OnKey;
            _player = new NativePlayer(Player, Post, () => Web.Focus(FocusState.Programmatic));
            // (No CoreWebView2Environment lookups first: on Xbox they don't find the console's web
            // runtime, and asking left the control unable to start.)
            Web.CoreWebView2Initialized += (s, a) =>
            {
                if (a.Exception != null) AppLog.Write("web view failed to initialise: " + a.Exception);
            };
            try
            {
                await Web.EnsureCoreWebView2Async();
            }
            catch (Exception ex)
            {
                AppLog.Write("web view failed to start: " + ex);
                Frame.Navigate(typeof(SetupPage), "The web view is unavailable on this console: " + ex.Message);
                return;
            }
            var core = Web.CoreWebView2;
            if (core == null)
            {
                AppLog.Write("web view did not start (no CoreWebView2 after EnsureCoreWebView2Async)");
                Frame.Navigate(typeof(SetupPage), "The web view did not start on this console. Press Connect to try again.");
                return;
            }
            try { AppLog.Write("web view started: " + core.Environment?.BrowserVersionString); } catch { }
            // The browser or a page process dying is logged and recovered from, not a crash.
            core.ProcessFailed += (s, a) =>
            {
                AppLog.Write("web process failed: " + a.ProcessFailedKind + " (" + a.Reason + ", exit " + a.ExitCode + ") " + a.ProcessDescription);
                if (a.ProcessFailedKind == Microsoft.Web.WebView2.Core.CoreWebView2ProcessFailedKind.BrowserProcessExited)
                    Frame.Navigate(typeof(SetupPage), "The web view stopped (" + a.Reason + "). Press Connect to start it again.");
                else if (a.ProcessFailedKind == Microsoft.Web.WebView2.Core.CoreWebView2ProcessFailedKind.RenderProcessExited
                    || a.ProcessFailedKind == Microsoft.Web.WebView2.Core.CoreWebView2ProcessFailedKind.RenderProcessUnresponsive)
                    Web.Reload();
            };
            await core.AddScriptToExecuteOnDocumentCreatedAsync(HostScript.OnDocumentCreated(ServerStore.IsXbox));
            core.WebMessageReceived += (s, a) => OnWebMessage(a.WebMessageAsJson);
            core.NavigationStarting += (s, a) => AppLog.Write("loading " + a.Uri.Split('?')[0]);
            core.NavigationCompleted += (s, a) =>
            {
                if (!a.IsSuccess) AppLog.Write("page failed to load: " + a.WebErrorStatus);
                if (!a.IsSuccess && a.WebErrorStatus != Microsoft.Web.WebView2.Core.CoreWebView2WebErrorStatus.OperationCanceled)
                    Frame.Navigate(typeof(SetupPage), "Could not load " + ServerStore.Url + ". Check the address and your network.");
            };
            // Tell the web app (which is signed in and can reach the server) that the last run ended while playing; once, a little after it loads.
            if (App.PreviousRunNote != null)
            {
                var note = App.PreviousRunNote;
                App.PreviousRunNote = null;
                core.NavigationCompleted += async (s, a) =>
                {
                    if (!a.IsSuccess || note == null) return;
                    var text = note;
                    note = null;
                    await System.Threading.Tasks.Task.Delay(4000);
                    Post(new JsonObject { ["type"] = JsonValue.CreateStringValue("previousRun"), ["text"] = JsonValue.CreateStringValue(text) });
                };
            }
            Web.Source = ServerStore.StartUri(ServerStore.Url);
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
                case "servers": Frame.Navigate(typeof(SetupPage)); break;
                case "log": AppLog.Write(msg.GetNamedString("text", "")); break;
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
                case VirtualKey.Escape:
                    // a keyboard on a PC: Escape closes the player; otherwise the page has it
                    if (!_player.IsOpen) return;
                    args.Handled = true;
                    _player.Stop(true);
                    break;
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
