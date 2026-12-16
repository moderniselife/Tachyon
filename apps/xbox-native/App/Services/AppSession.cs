using System;
using Tachyon.Core;
using Tachyon.XboxNative.Shell;
using Windows.ApplicationModel.Core;
using Windows.UI.Core;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.Services
{
    /// <summary>
    /// The app's one sign-in and API client. Screens use AppSession.Api for server calls and AppSession.Store for
    /// who is signed in. When the server ends the session (401) the token is dropped and the sign-in screen opens.
    /// </summary>
    public static class AppSession
    {
        static readonly Lazy<TachyonSession> session = new Lazy<TachyonSession>(Create);

        public static TachyonSession Current => session.Value;
        public static ApiClient Api => Current.Api;
        public static SessionStore Store => Current.Store;

        /// <summary>A profile was chosen since the app started ("Who's watching?" is asked once per start).</summary>
        public static bool PickedThisLaunch { get; set; }

        /// <summary>The start-up profile check already ran.</summary>
        public static bool StartChecked { get; set; }

        static TachyonSession Create()
        {
            var s = new TachyonSession(new LocalSettingsStore(), new VaultSecretStore());
            s.SignedOut += OnSignedOut;
            return s;
        }

        /// <summary>Call once at start-up so a 401 is handled even before a sign-in screen has been shown.</summary>
        public static void Start() => _ = Current;

        static async void OnSignedOut()
        {
            PickedThisLaunch = false;
            StartChecked = false;
            var dispatcher = CoreApplication.MainView.CoreWindow.Dispatcher;
            await dispatcher.RunAsync(CoreDispatcherPriority.Normal, () =>
            {
                if (Window.Current?.Content is Frame frame)
                {
                    Router.Default.Navigate(frame, RouteTable.Auth);
                    frame.BackStack.Clear();
                }
            });
        }
    }
}
