using Tachyon.XboxNative.Shell;
using Windows.ApplicationModel.Activation;
using Windows.ApplicationModel.Core;
using Windows.UI;
using Windows.UI.ViewManagement;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative
{
    sealed partial class App : Application
    {
        public App()
        {
            InitializeComponent();
            // The gamepad drives everything: no mouse cursor, no "mouse mode" prompts.
            if (Windows.System.Profile.AnalyticsInfo.VersionInfo.DeviceFamily == "Windows.Xbox")
                RequiresPointerMode = ApplicationRequiresPointerMode.WhenRequested;
            Suspending += (s, e) => e.SuspendingOperation.GetDeferral().Complete();
        }

        protected override void OnLaunched(LaunchActivatedEventArgs e)
        {
            if (Windows.System.Profile.AnalyticsInfo.VersionInfo.DeviceFamily == "Windows.Xbox")
            {
                // draw edge to edge; screens pad for the TV safe area themselves
                ApplicationView.GetForCurrentView().SetDesiredBoundsMode(ApplicationViewBoundsMode.UseCoreWindow);
                ApplicationViewScaling.TrySetDisableLayoutScaling(true);
            }
            else
            {
                // On a PC the app draws under the title bar, like the other Tachyon apps; the window's
                // own buttons stay, on a transparent bar.
                CoreApplication.GetCurrentView().TitleBar.ExtendViewIntoTitleBar = true;
                var bar = ApplicationView.GetForCurrentView().TitleBar;
                bar.ButtonBackgroundColor = Colors.Transparent;
                bar.ButtonInactiveBackgroundColor = Colors.Transparent;
                bar.ButtonForegroundColor = Colors.White;
            }

            // The shell (top bar, page frame, back handling) is the window's content; screens open inside it.
            if (!(Window.Current.Content is ShellPage)) Window.Current.Content = new ShellPage();
            Window.Current.Activate();
        }
    }
}
