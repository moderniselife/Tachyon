using System;
using Windows.ApplicationModel;
using Windows.ApplicationModel.Activation;
using Windows.UI.ViewManagement;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.Xbox
{
    sealed partial class App : Application
    {
        /// <summary>What the last run was playing when it ended with no error (null: it ended well); sent to the web app once.</summary>
        public static string PreviousRunNote;

        public App()
        {
            InitializeComponent();
            // The gamepad drives everything: no mouse cursor, no "mouse mode" prompts.
            if (ServerStore.IsXbox) RequiresPointerMode = ApplicationRequiresPointerMode.WhenRequested;
            Suspending += (s, e) => { RunMarker.Clean(); e.SuspendingOperation.GetDeferral().Complete(); };
            Resuming += (s, e) => RunMarker.Note("running");
            // the last run ended with no error and no goodbye while playing: nothing else can record that
            PreviousRunNote = RunMarker.TakeUnexpectedEnd();
            if (PreviousRunNote != null) AppLog.Write("last run ended while playing, with no error: " + PreviousRunNote);
            RunMarker.Note("running");
            UnhandledException += (s, e) => AppLog.Crash(e.Message + Environment.NewLine + e.Exception + Environment.NewLine + e.Exception?.StackTrace);
            System.Threading.Tasks.TaskScheduler.UnobservedTaskException += (s, e) => AppLog.Write("unobserved task error: " + e.Exception);
            // Before any web view starts (as Microsoft's Xbox WebView2 samples do): the remote's media
            // keys come to the app, and the page loads on the app's own background colour.
            Environment.SetEnvironmentVariable("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "--disable-features=HardwareMediaKeyHandling");
            Environment.SetEnvironmentVariable("WEBVIEW2_DEFAULT_BACKGROUND_COLOR", "FF07080C");
        }

        protected override void OnLaunched(LaunchActivatedEventArgs e)
        {
            // On Xbox draw edge to edge: the web layout pads for the TV safe area itself.
            if (ServerStore.IsXbox)
            {
                ApplicationView.GetForCurrentView().SetDesiredBoundsMode(ApplicationViewBoundsMode.UseCoreWindow);
                // XAML is drawn at 200% on Xbox by default: the setup screen came out huge and the web
                // view got half the TV's pixels. Use the screen's real resolution.
                if (!ApplicationViewScaling.TrySetDisableLayoutScaling(true)) AppLog.Write("could not turn off layout scaling");
            }

            if (!(Window.Current.Content is Frame frame))
            {
                frame = new Frame();
                Window.Current.Content = frame;
            }
            if (frame.Content == null)
            {
                var crash = AppLog.TakeCrash();
                AppLog.Write("launched " + Package.Current.Id.Version.Major + "." + Package.Current.Id.Version.Minor + "." + Package.Current.Id.Version.Build
                    + " on " + Windows.System.Profile.AnalyticsInfo.VersionInfo.DeviceFamily
                    + (crash != null ? " (after a crash)" : ""));
                // after a crash, say what happened instead of crashing again straight away
                if (ServerStore.Url == null || crash != null)
                    frame.Navigate(typeof(SetupPage), crash != null ? "Tachyon stopped last time: " + FirstLine(crash) : null);
                else frame.Navigate(typeof(MainPage));
            }
            Window.Current.Activate();
        }

        static string FirstLine(string s)
        {
            var i = s.IndexOfAny(new[] { '\r', '\n' });
            return (i < 0 ? s : s.Substring(0, i)).Trim();
        }
    }
}
