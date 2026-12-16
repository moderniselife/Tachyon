using Tachyon.XboxNative.Shell;
using Windows.ApplicationModel.Activation;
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

            if (!(Window.Current.Content is Frame frame))
            {
                frame = new Frame();
                Window.Current.Content = frame;
            }
            if (frame.Content == null) Router.Default.Navigate(frame, RouteTable.Home);
            Window.Current.Activate();
        }
    }
}
