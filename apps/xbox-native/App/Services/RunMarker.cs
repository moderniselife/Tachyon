using System;
using System.IO;
using Tachyon.Core.Diagnostics;
using Windows.Storage;

namespace Tachyon.XboxNative.Services
{
    /// <summary>
    /// Notices when the last run of the app ended without a word. A normal end (Home, close) always raises Suspending, which removes
    /// this file; a crash inside the console's media pipeline or a memory-limit kill raises nothing, so the file is still here at the next
    /// start with the last thing noted in it (what was playing). That becomes a crash report, so the server's log shows it.
    /// </summary>
    public static class RunMarker
    {
        static string FilePath => Path.Combine(ApplicationData.Current.LocalFolder.Path, "running.txt");

        /// <summary>What the last run was doing when it ended unannounced; null when it ended normally or was not playing.</summary>
        public static string TakeUnexpectedEnd()
        {
            try
            {
                if (!File.Exists(FilePath)) return null;
                var note = File.ReadAllText(FilePath);
                File.Delete(FilePath);
                return PlayBreadcrumb.WasPlaying(note) ? note : null;
            }
            catch (Exception) { return null; }
        }

        /// <summary>Notes what is going on now (overwrites the last note).</summary>
        public static void Note(string note)
        {
            try { File.WriteAllText(FilePath, note ?? "running"); } catch (Exception) { /* a note must never take the app down */ }
        }

        /// <summary>The app is being suspended: a normal end, nothing to report.</summary>
        public static void Clean()
        {
            try { File.Delete(FilePath); } catch (Exception) { }
        }
    }
}
