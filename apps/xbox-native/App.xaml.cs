using System;
using Tachyon.Core;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Tachyon.XboxNative.SignIn;
using Windows.ApplicationModel.Activation;
using Windows.ApplicationModel.Core;
using Windows.UI;
using Windows.UI.Core;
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
            Suspending += (s, e) => { RunMarker.Clean(); e.SuspendingOperation.GetDeferral().Complete(); };
            // Resuming from Home while a video was playing: playback carries on (or not), so note it again when it does.
            Resuming += (s, e) => RunMarker.Resumed();
            // a crash is saved on the device and sent to the server on the next signed-in start
            CrashLog.Install(this);
            // the last run ended with no error and no goodbye while playing: that is the crash nothing else can record
            var trail = RunMarker.TakeUnexpectedEnd();
            CrashLog.ReportUnexpectedEnd(trail);
            PlaySafe.Start(trail);
            RunMarker.Running();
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
            if (!(Window.Current.Content is ShellPage))
            {
                var shell = new ShellPage();
                Window.Current.Content = shell;
                // Show the window before opening any screen. On an Xbox the launch screen (the comet) only
                // goes once the app has drawn a frame, and with the sign-in screen (frosted glass and all)
                // built before Activate it stayed up for good over a working app until you went Home and
                // back. So the first frame is the bare shell, and sign-in opens on the next turn.
                Window.Current.Activate();
                var _ = shell.Dispatcher.RunAsync(CoreDispatcherPriority.Low, () =>
                {
                    // Sign-in comes first: the "auth" route asks for the server, the account and the profile
                    // as needed, then carries on to Home.
                    if (Smoke.Run(shell)) return;
                    shell.GoTop(RouteTable.Auth);
                    WireSignIn(shell);
                });
                return;
            }
            Window.Current.Activate();
        }

        /// <summary>
        /// Keeps the app and the sign-in in step: a session the server ended (401) goes back to the sign-in
        /// route, and nothing but the sign-in screens can be shown while there is no server or account
        /// (Back from the first sign-in screen would otherwise land on Home).
        /// </summary>
        static void WireSignIn(ShellPage shell)
        {
            AppSession.Start();
            AppSession.Current.SignedOut += () =>
            {
                // may arrive on any thread; AppSession has already reset "profile chosen this launch"
                var _ = shell.Dispatcher.RunAsync(CoreDispatcherPriority.Normal, () => BackToSignIn(shell));
            };
            shell.ContentHost.Navigated += (s, e) =>
            {
                if (!NeedsSignIn()) { CrashLog.SendPending(); CrashLog.ShowOnce(shell); } // signed in: send last time's crash, if any, and say what is known
                if (IsSignInPage(e.SourcePageType) || !NeedsSignIn()) return;
                // navigating from inside a navigation is refused: step out of it first
                var _ = shell.Dispatcher.RunAsync(CoreDispatcherPriority.Normal, () => BackToSignIn(shell));
            };
        }

        static bool IsSignInPage(Type page) =>
            page == typeof(AuthGatePage) || page == typeof(ConnectPage) || page == typeof(LoginPage) || page == typeof(ProfilesPage);

        /// <summary>No server address or no token: only the sign-in screens may show.</summary>
        static bool NeedsSignIn()
        {
            var step = AuthFlow.Next(AppSession.Store.Current, AppSession.PickedThisLaunch, AppSession.StartChecked);
            return step == AuthStep.Connect || step == AuthStep.SignIn;
        }

        static void BackToSignIn(ShellPage shell)
        {
            if (shell.Place?.Route == RouteTable.Auth) AuthNav.Continue(shell.ContentHost); // already in the flow: re-evaluate it
            else shell.GoTop(RouteTable.Auth);
        }
    }
}
