using System;
using System.IO;
using Tachyon.Core.Diagnostics;
using Windows.Storage;
using Windows.System;

namespace Tachyon.XboxNative.Services
{
    /// <summary>
    /// Notices when the last run of the app ended without a word. A normal end (Home, close) always raises Suspending, which removes
    /// this file; a crash inside the console's media pipeline or a memory-limit kill raises nothing, so the file is still here at the next
    /// start. While the player is open the file is a trail: one line per step, on disk before the step is taken, so its last line is
    /// where the app died. That becomes a crash report, so the server's log shows it.
    /// </summary>
    public static class RunMarker
    {
        static readonly object gate = new object();
        static PlayTrail trail;

        static string FilePath => Path.Combine(ApplicationData.Current.LocalFolder.Path, "running.txt");

        /// <summary>What the last run was doing when it ended unannounced; null when it ended normally or was not playing.</summary>
        public static string TakeUnexpectedEnd()
        {
            try
            {
                if (!File.Exists(FilePath)) return null;
                var note = File.ReadAllText(FilePath);
                File.Delete(FilePath);
                return PlayBreadcrumb.WasPlaying(note) || PlayBreadcrumb.WasOpening(note) ? note : null;
            }
            catch (Exception) { return null; }
        }

        /// <summary>A screen is about to open: noted first, so a crash while it opens says which one.</summary>
        public static void Opening(string route)
        {
            lock (gate) { if (trail == null) Write(PlayBreadcrumb.Opening(route, Memory(), CrashLog.Version())); }
        }

        /// <summary>The screen has been up for a few seconds.</summary>
        public static void Opened()
        {
            lock (gate) { if (trail == null) Write("running"); }
        }

        /// <summary>Play was pressed: starts a new trail, before anything of the player exists.</summary>
        public static void BeginPlaying()
        {
            lock (gate) trail = new PlayTrail(DateTime.UtcNow);
            Step("play pressed, version " + CrashLog.Version() + ", mode " + PlaySafety.Name(PlaySafe.Step));
        }

        /// <summary>The next thing the player is about to do (or was just told). Safe from any thread; does nothing when no trail is open.</summary>
        public static void Step(string what)
        {
            lock (gate)
            {
                if (trail == null) return;
                trail.Add(what, DateTime.UtcNow, Memory());
                Write(trail.Text);
            }
        }

        /// <summary>The player closed in the normal way (or the app has just started): the app is running, not playing.</summary>
        public static void Running()
        {
            lock (gate) { trail = null; Write("running"); }
        }

        /// <summary>The app is being suspended: a normal end, nothing to report.</summary>
        public static void Clean()
        {
            lock (gate) { try { File.Delete(FilePath); } catch (Exception) { } }
        }

        /// <summary>Back from Home: the note comes back, with the trail if the player is still open.</summary>
        public static void Resumed()
        {
            lock (gate)
            {
                if (trail == null) { Write("running"); return; }
            }
            Step("back from Home");
        }

        // Written through to the disk: a process that is killed a moment later must not take the line with it.
        static void Write(string text)
        {
            try
            {
                var bytes = System.Text.Encoding.UTF8.GetBytes(text);
                using (var f = new FileStream(FilePath, FileMode.Create, FileAccess.Write, FileShare.Read)) { f.Write(bytes, 0, bytes.Length); f.Flush(true); }
            }
            catch (Exception) { /* a note must never take the app down */ }
        }

        static string Memory()
        {
            try { return (MemoryManager.AppMemoryUsage >> 20) + "/" + (MemoryManager.AppMemoryUsageLimit >> 20) + " MB"; }
            catch (Exception) { return null; }
        }
    }
}
