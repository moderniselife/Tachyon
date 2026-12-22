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
        // A background task that failed without ending the app goes in its own file, so it can never replace the
        // report of a crash that did end the app (it used to, and hid what the crash was).
        const string BackgroundFileName = "last-background-failure.json";
        static bool installed, sending;

        static string FilePath => Path.Combine(ApplicationData.Current.LocalFolder.Path, FileName);
        static string BackgroundFilePath => Path.Combine(ApplicationData.Current.LocalFolder.Path, BackgroundFileName);

        /// <summary>Called once, from the App constructor.</summary>
        public static void Install(Application app)
        {
            if (installed) return;
            installed = true;
            app.UnhandledException += (s, e) => Save(e.Exception, e.Message, FilePath);
            // A task nobody awaited failing doesn't end the app, but it's usually a bug worth seeing.
            TaskScheduler.UnobservedTaskException += (s, e) => Save(e.Exception, "a background task failed (the app kept running)", BackgroundFilePath);
        }

        /// <summary>
        /// The last run ended while playing with no error raised (the console's media pipeline or its memory limit took the whole app).
        /// Kept as a crash report with what was playing, unless a real crash report is already waiting.
        /// </summary>
        public static void ReportUnexpectedEnd(string note)
        {
            if (note == null) return;
            try
            {
                if (File.Exists(FilePath)) return;
                var report = CrashReport.From(null, "The app ended while playing, with no error. Last step: " + PlayTrail.LastStep(note), "player", Version(), Device(), DateTime.UtcNow);
                report.Details = note;
                File.WriteAllText(FilePath, report.ToFileText());
            }
            catch (Exception) { }
        }

        /// <summary>Writes the report straight away and synchronously: the app may be gone a moment later.</summary>
        static void Save(Exception e, string message, string path)
        {
            try
            {
                string screen = null;
                try { screen = Shell.ShellPage.Current?.Place?.Route; } catch (Exception) { }
                var report = CrashReport.From(e, message, screen, Version(), Device(), DateTime.UtcNow);
                File.WriteAllText(path, report.ToFileText());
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
                foreach (var path in new[] { FilePath, BackgroundFilePath })
                {
                    if (!File.Exists(path)) continue;
                    var report = CrashReport.FromFileText(File.ReadAllText(path));
                    var stale = report == null || (DateTime.UtcNow - File.GetLastWriteTimeUtc(path)).TotalDays > 7;
                    if (!stale) await AppSession.Api.ReportCrashAsync(report);
                    File.Delete(path);
                }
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
