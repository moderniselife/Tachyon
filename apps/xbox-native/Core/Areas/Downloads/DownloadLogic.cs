using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Tachyon.Core
{
    /// <summary>The pure rules of offline downloads (Android's OfflineLogic): quality ladder, sizes, file names, states, storage budget.</summary>
    public static class DownloadLogic
    {
        /// <summary>The server's ladder: label, hint and video+audio kbit/s (null = the source file).</summary>
        public sealed class Rung
        {
            public Rung(string id, string label, string hint, int? kbps) { Id = id; Label = label; Hint = hint; Kbps = kbps; }
            public string Id { get; }
            public string Label { get; }
            public string Hint { get; }
            public int? Kbps { get; }
        }

        public static readonly IReadOnlyList<Rung> Rungs = new[]
        {
            new Rung("original", "Original", "The file as it is", null),
            new Rung("high", "High", "1080p, up to 8 Mbps", 8000 + 128),
            new Rung("medium", "Medium", "720p, up to 4 Mbps", 4000 + 128),
            new Rung("low", "Low", "480p, up to 1.5 Mbps", 1500 + 96),
        };

        public static string Label(string quality)
        {
            var r = Rungs.FirstOrDefault(x => x.Id == quality);
            if (r != null) return r.Label;
            return string.IsNullOrEmpty(quality) ? "" : char.ToUpperInvariant(quality[0]) + quality.Substring(1);
        }

        /// <summary>Estimated bytes of a download before the server made it, like the server's own estimate; null when unknown.</summary>
        public static long? EstimateBytes(string quality, long? durationMs, long? originalBytes = null)
        {
            var rung = Rungs.FirstOrDefault(x => x.Id == quality);
            if (rung == null) return null;
            if (rung.Kbps == null) return originalBytes;
            if (durationMs == null || durationMs <= 0) return null;
            return (long)Math.Round(rung.Kbps.Value * 1000.0 / 8.0 * (durationMs.Value / 1000.0) * 1.03, MidpointRounding.AwayFromZero);
        }

        /// <summary>"4.2 GB" (decimal units, like the server and the other apps).</summary>
        public static string Size(long bytes)
        {
            if (bytes <= 0) return "0 B";
            var units = new[] { "B", "kB", "MB", "GB", "TB" };
            var v = (double)bytes;
            var i = 0;
            while (v >= 1000 && i < units.Length - 1) { v /= 1000; i++; }
            return i == 0 ? bytes + " B" : v.ToString("0.0", CultureInfo.InvariantCulture) + " " + units[i];
        }

        /// <summary>Watched once 92% in, or within 3 minutes of the end of anything over 30 minutes (the server's rule).</summary>
        public static bool Finished(long positionMs, long? durationMs)
        {
            if (durationMs == null || durationMs <= 0) return false;
            var d = durationMs.Value;
            return positionMs * 100 >= d * 92 || (d > 30 * 60_000 && d - positionMs <= 3 * 60_000);
        }

        /// <summary>What to show for an item's state, in one line.</summary>
        public static string Status(OfflineItem i)
        {
            switch (i.Phase)
            {
                case DownloadPhase.Preparing:
                    return i.Progress <= 0 ? "Waiting for the server" : "Server is preparing " + Percent(i.Progress);
                case DownloadPhase.Downloading:
                    return "Downloading " + Percent(i.Progress);
                case DownloadPhase.Failed:
                    return "Failed" + (string.IsNullOrWhiteSpace(i.Error) ? "" : ": " + i.Error);
                default:
                    return "On this device";
            }
        }

        static string Percent(double p) => (int)(Math.Max(0, Math.Min(1, p)) * 100) + "%";

        /// <summary>File extension for a download: the served path's, else mp4.</summary>
        public static string Extension(string url)
        {
            var path = (url ?? "").Split('?')[0];
            path = path.Substring(path.LastIndexOf('/') + 1);
            var dot = path.LastIndexOf('.');
            var ext = dot < 0 ? "" : path.Substring(dot + 1).ToLowerInvariant();
            return ext == "mp4" || ext == "m4v" || ext == "mkv" || ext == "mov" || ext == "webm" ? ext : "mp4";
        }

        // ---- file names (all inside the downloads folder, all starting with the job id so a removal finds them) ----

        /// <summary>Job ids come from the server; keep only what is safe in a file name.</summary>
        public static string Safe(string jobId)
        {
            var s = new string((jobId ?? "").Where(c => char.IsLetterOrDigit(c) || c == '-' || c == '_').ToArray());
            return s.Length == 0 ? "job" : s;
        }

        public static string VideoName(string jobId, string url) => Safe(jobId) + "." + Extension(url);
        public static string PartName(string jobId, string url) => VideoName(jobId, url) + ".part";
        public static string SubtitleName(string jobId, int index) => Safe(jobId) + "." + index.ToString(CultureInfo.InvariantCulture) + ".vtt";
        /// <summary>True for every file that belongs to the job (video, partial video, subtitles).</summary>
        public static bool BelongsTo(string jobId, string fileName) => (fileName ?? "").StartsWith(Safe(jobId) + ".", StringComparison.Ordinal);

        // ---- the list ----

        /// <summary>Unfinished first, then by title and episode.</summary>
        public static List<OfflineItem> Sorted(IEnumerable<OfflineItem> items) =>
            items.OrderBy(i => i.Done).ThenBy(i => i.Title.ToLowerInvariant(), StringComparer.Ordinal).ThenBy(i => i.Subtitle ?? "", StringComparer.Ordinal).ToList();

        /// <summary>Total bytes of finished downloads.</summary>
        public static long Used(IEnumerable<OfflineItem> items) => items.Where(i => i.Done).Sum(i => i.SizeBytes);

        /// <summary>The line under "Downloads": how many are on the device and how much they take.</summary>
        public static string Summary(IReadOnlyCollection<OfflineItem> items, bool online)
        {
            var parts = new List<string>();
            if (!online) parts.Add("Offline: downloads still play");
            if (items.Count > 0) parts.Add(items.Count(i => i.Done) + " on this device, " + Size(Used(items)));
            return string.Join("  ·  ", parts);
        }

        // ---- the queue ----

        /// <summary>How many copies run at once.</summary>
        public const int MaxRunning = 2;

        /// <summary>Which waiting downloads may start now, given the ones already running (oldest first).</summary>
        public static List<string> NextToStart(IEnumerable<OfflineItem> items, ICollection<string> running, int max = MaxRunning)
        {
            var room = Math.Max(0, max - running.Count);
            return items.Where(i => !i.Done && !i.Failed && !running.Contains(i.JobId)).OrderBy(i => i.AddedAt).Take(room).Select(i => i.JobId).ToList();
        }

        /// <summary>What the copy should do with the server's answer about a job.</summary>
        public enum ServerStep { Wait, Ready, Failed, Gone }

        public static ServerStep StepFor(ServerDownload job)
        {
            if (job == null) return ServerStep.Gone;
            if (job.State == "ready" && !string.IsNullOrEmpty(job.FileUrl)) return ServerStep.Ready;
            if (job.State == "failed") return ServerStep.Failed;
            return ServerStep.Wait;
        }

        // ---- the storage budget ----

        /// <summary>Always left free on the drive for Windows and the apps on it.</summary>
        public const long ReserveBytes = 2_000_000_000L;

        /// <summary>Null when <paramref name="needBytes"/> fits (leaving the reserve free); otherwise a plain sentence. An unknown size or free space is let through.</summary>
        public static string BudgetProblem(long? needBytes, long? freeBytes, long reserve = ReserveBytes)
        {
            if (needBytes == null || needBytes <= 0 || freeBytes == null) return null;
            if (needBytes.Value + reserve <= freeBytes.Value) return null;
            var room = Math.Max(0, freeBytes.Value - reserve);
            return "There isn't enough space on this device: it needs about " + Size(needBytes.Value) + " and there is room for " + Size(room) + ". Remove a download and try again.";
        }

        // ---- addresses ----

        /// <summary>The address to copy a job's file or subtitle from: resolved against the server, with the sign-in token only for the person's own server (Urls.Media).</summary>
        public static string SourceUrl(string baseUrl, string url, string token) => Urls.Media(baseUrl, url, token);
    }
}
