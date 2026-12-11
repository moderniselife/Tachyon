using System;
using System.IO;
using Windows.Storage;

namespace Tachyon.Xbox
{
    /// <summary>
    /// A small log in the app's LocalState folder (tachyon.log), readable from the Xbox Device
    /// Portal (File explorer > LocalAppData > Tachyon.Xbox_... > LocalState). A crash also leaves
    /// crash.txt, shown on the next launch.
    /// </summary>
    static class AppLog
    {
        const long MaxBytes = 512 * 1024;

        static string Folder => ApplicationData.Current.LocalFolder.Path;

        public static void Write(string line)
        {
            try
            {
                var path = Path.Combine(Folder, "tachyon.log");
                var fi = new FileInfo(path);
                if (fi.Exists && fi.Length > MaxBytes)
                {
                    File.Delete(Path.Combine(Folder, "tachyon.old.log"));
                    File.Move(path, Path.Combine(Folder, "tachyon.old.log"));
                }
                File.AppendAllText(path, DateTimeOffset.Now.ToString("yyyy-MM-dd HH:mm:ss.fff zzz") + "  " + line + Environment.NewLine);
            }
            catch
            {
                // logging must never take the app down
            }
        }

        /// <summary>Records a crash, to show on the next launch.</summary>
        public static void Crash(string what)
        {
            Write("CRASH " + what);
            try { File.WriteAllText(Path.Combine(Folder, "crash.txt"), what); } catch { }
        }

        /// <summary>The last crash's description, once (null when the last run ended well).</summary>
        public static string TakeCrash()
        {
            try
            {
                var path = Path.Combine(Folder, "crash.txt");
                if (!File.Exists(path)) return null;
                var text = File.ReadAllText(path);
                File.Delete(path);
                return text;
            }
            catch
            {
                return null;
            }
        }
    }
}
