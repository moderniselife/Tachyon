using System;
using System.IO;
using Windows.Storage;

namespace Tachyon.Xbox
{
    /// <summary>
    /// Notices when the last run of the app ended without a word. A normal end (Home, close) always raises Suspending, which removes
    /// this file; a crash inside the console's media pipeline or a memory-limit kill raises nothing, so the file is still here at the next
    /// start with the last thing noted in it (what was playing). The web app sends that to the server's log (see web/src/lib/hostCrash.ts).
    /// </summary>
    static class RunMarker
    {
        public const string PlayingPrefix = "playing";
        static string FilePath => Path.Combine(ApplicationData.Current.LocalFolder.Path, "running.txt");

        /// <summary>What the last run was playing when it ended unannounced; null when it ended normally or was not playing.</summary>
        public static string TakeUnexpectedEnd()
        {
            try
            {
                if (!File.Exists(FilePath)) return null;
                var note = File.ReadAllText(FilePath);
                File.Delete(FilePath);
                return note.StartsWith(PlayingPrefix, StringComparison.Ordinal) ? note : null;
            }
            catch (Exception) { return null; }
        }

        public static void Note(string note)
        {
            try { File.WriteAllText(FilePath, note ?? "running"); } catch (Exception) { /* a note must never take the app down */ }
        }

        public static void Clean()
        {
            try { File.Delete(FilePath); } catch (Exception) { }
        }
    }
}
