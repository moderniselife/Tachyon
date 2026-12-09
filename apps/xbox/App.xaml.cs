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
            RequiresPointerMode = ApplicationRequiresPointerMode.WhenRequested;
            Suspending += (s, e) => e.SuspendingOperation.GetDeferral().Complete();
        }

        protected override void OnLaunched(LaunchActivatedEventArgs e)
        {
            // Draw edge to edge: the web layout pads for the TV safe area itself.
            ApplicationView.GetForCurrentView().SetDesiredBoundsMode(ApplicationViewBoundsMode.UseCoreWindow);

            if (!(Window.Current.Content is Frame frame))
            {
                frame = new Frame();
                Window.Current.Content = frame;
            }
            if (frame.Content == null)
            {
                if (ServerStore.Url == null) frame.Navigate(typeof(SetupPage));
                else frame.Navigate(typeof(MainPage));
            }
            Window.Current.Activate();
        }
    }
}
