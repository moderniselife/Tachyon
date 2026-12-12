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
        public App()
        {
            InitializeComponent();
            // The gamepad drives everything: no mouse cursor, no "mouse mode" prompts.
            if (ServerStore.IsXbox) RequiresPointerMode = ApplicationRequiresPointerMode.WhenRequested;
            Suspending += (s, e) => e.SuspendingOperation.GetDeferral().Complete();
            UnhandledException += (s, e) => AppLog.Crash(e.Message + Environment.NewLine + e.Exception);
            System.Threading.Tasks.TaskScheduler.UnobservedTaskException += (s, e) => AppLog.Write("unobserved task error: " + e.Exception);
        }

        protected override void OnLaunched(LaunchActivatedEventArgs e)
        {
            // On Xbox draw edge to edge: the web layout pads for the TV safe area itself.
            if (ServerStore.IsXbox) ApplicationView.GetForCurrentView().SetDesiredBoundsMode(ApplicationViewBoundsMode.UseCoreWindow);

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
