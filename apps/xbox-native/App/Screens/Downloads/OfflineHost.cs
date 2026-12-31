using System;
using System.IO;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.Core.Playback;
using Tachyon.XboxNative.Player.Engine;
using Tachyon.XboxNative.Services;
using Windows.ApplicationModel.Core;
using Windows.Networking.Connectivity;
using Windows.Storage;
using Windows.UI.Core;

namespace Tachyon.XboxNative.DownloadScreens
{
    /// <summary>
    /// The app's one download manager: the controller (Core) wired to this device. Downloads live in the app's local folder
    /// (LocalFolder\downloads), so Windows removes them with the app and they never need a permission.
    /// </summary>
    internal static class OfflineHost
    {
        static readonly object gate = new object();
        static OfflineController controller;
        static bool started;

        public static OfflineController Controller
        {
            get { lock (gate) { if (controller == null) controller = Create(); return controller; } }
        }

        static OfflineController Create()
        {
            var dir = Path.Combine(ApplicationData.Current.LocalFolder.Path, "downloads");
            var c = new OfflineController(AppSession.Api, new OfflineStore(dir), new BackgroundTransfer(), ProfileOnUiThread, FreeBytesAsync)
            {
                TokenSource = () => AppSession.Store.Current.Token,
            };
            // progress watched with no network goes up as soon as there is one again
            NetworkInformation.NetworkStatusChanged += s => { if (Online) { var _ = c.SyncProgressAsync(); } };
            return c;
        }

        /// <summary>The device has a way to the internet.</summary>
        public static bool Online
        {
            get
            {
                try
                {
                    var p = NetworkInformation.GetInternetConnectionProfile();
                    return p != null && p.GetNetworkConnectivityLevel() == NetworkConnectivityLevel.InternetAccess;
                }
                catch (Exception) { return true; }
            }
        }

        /// <summary>Once someone is signed in: carries on with every copy that was not finished and sends progress that waited. Safe to call often.</summary>
        public static void EnsureStarted()
        {
            if (started || string.IsNullOrEmpty(AppSession.Store.Current.Token)) return;
            started = true;
            var c = Controller;
            c.ResumeAll();
            var _ = c.SyncProgressAsync();
        }

        /// <summary>DeviceProfileProvider asks the display and must run on the UI thread; the controller calls from anywhere.</summary>
        static async Task<DeviceProfile> ProfileOnUiThread()
            => DeviceProfileBuilder.WithSurround(await ProfileOnUiThreadRaw(), AppSession.Store.Current.KeepSurround);

        static Task<DeviceProfile> ProfileOnUiThreadRaw()
        {
            var dispatcher = CoreApplication.MainView.CoreWindow.Dispatcher;
            if (dispatcher.HasThreadAccess) return DeviceProfileProvider.GetAsync();
            var done = new TaskCompletionSource<DeviceProfile>();
            var _ = dispatcher.RunAsync(CoreDispatcherPriority.Normal, async () =>
            {
                try { done.SetResult(await DeviceProfileProvider.GetAsync()); }
                catch (Exception e) { done.SetException(e); }
            });
            return done.Task;
        }

        static async Task<long?> FreeBytesAsync()
        {
            var props = await ApplicationData.Current.LocalFolder.Properties.RetrievePropertiesAsync(new[] { "System.FreeSpace" });
            object v;
            return props.TryGetValue("System.FreeSpace", out v) && v is ulong ? (long?)(long)(ulong)v : null;
        }
    }
}
