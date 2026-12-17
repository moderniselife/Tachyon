using System;
using System.IO;
using System.Threading.Tasks;
using Tachyon.Core.Diagnostics;
using Windows.ApplicationModel;
using Windows.Security.ExchangeActiveSyncProvisioning;
using Windows.Storage;
using Windows.System.Profile;
using Windows.UI.Xaml;

namespace Tachyon.XboxNative.Services
{
    /// <summary>
    /// Keeps the last crash on the device (what went wrong, where, on which screen) and sends it to the
    /// server the next time the app starts signed in (POST /clients/crashes), where it lands in the
    /// server's log. The crash itself still ends the app: a half-broken app is worse than a restart.
    /// </summary>
    public static class CrashLog
    {
        const string FileName = "last-crash.json";
        static bool installed, sending;

        static string FilePath => Path.Combine(ApplicationData.Current.LocalFolder.Path, FileName);

        /// <summary>Called once, from the App constructor.</summary>
        public static void Install(Application app)
        {
            if (installed) return;
            installed = true;
            app.UnhandledException += (s, e) => Save(e.Exception, e.Message);
            // A task nobody awaited failing doesn't end the app, but it's usually a bug worth seeing.
            TaskScheduler.UnobservedTaskException += (s, e) => Save(e.Exception, "a background task failed (the app kept running)");
        }

        /// <summary>Writes the report straight away and synchronously: the app may be gone a moment later.</summary>
        static void Save(Exception e, string message)
        {
            try
            {
                string screen = null;
                try { screen = Shell.ShellPage.Current?.Place?.Route; } catch (Exception) { }
                var report = CrashReport.From(e, message, screen, Version(), Device(), DateTime.UtcNow);
                File.WriteAllText(FilePath, report.ToFileText());
            }
            catch (Exception)
            {
                // nothing more can be done while crashing
            }
        }

        /// <summary>
        /// Sends a saved crash once the app is signed in; deletes it when the server has it, or when it's
        /// unreadable or over a week old. Safe to call often: it does the work once at a time.
        /// </summary>
        public static async void SendPending()
        {
            if (sending || string.IsNullOrEmpty(AppSession.Store.Current.Token)) return;
            sending = true;
            try
            {
                if (!File.Exists(FilePath)) return;
                var report = CrashReport.FromFileText(File.ReadAllText(FilePath));
                var stale = report == null || (DateTime.UtcNow - File.GetLastWriteTimeUtc(FilePath)).TotalDays > 7;
                if (!stale) await AppSession.Api.ReportCrashAsync(report);
                File.Delete(FilePath);
            }
            catch (Exception)
            {
                // offline or the server said no: try again next launch
            }
            finally
            {
                sending = false;
            }
        }

        static string Version()
        {
            try
            {
                var v = Package.Current.Id.Version;
                return v.Major + "." + v.Minor + "." + v.Build + "." + v.Revision;
            }
            catch (Exception) { return null; }
        }

        static string Device()
        {
            try
            {
                var family = AnalyticsInfo.VersionInfo.DeviceFamily;
                var product = new EasClientDeviceInformation().SystemProductName;
                return string.IsNullOrEmpty(product) ? family : family + " (" + product + ")";
            }
            catch (Exception) { return null; }
        }
    }
}
