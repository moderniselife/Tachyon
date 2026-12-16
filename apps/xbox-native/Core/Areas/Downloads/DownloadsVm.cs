using System;
using System.Collections.Generic;
using System.Linq;

namespace Tachyon.Core
{
    /// <summary>
    /// The Downloads screen (DownloadsScreen in Android's DownloadsScreen.kt): everything on it comes from the local store, so it
    /// opens and plays with no network. Raises PropertyChanged for <see cref="Items"/> and <see cref="Summary"/> when the store changes
    /// (possibly from another thread: the screen marshals to its own).
    /// </summary>
    public sealed class DownloadsVm : Observable, IDisposable
    {
        readonly OfflineController controller;
        List<OfflineItem> items;
        bool online = true;

        public DownloadsVm(OfflineController controller)
        {
            this.controller = controller ?? throw new ArgumentNullException(nameof(controller));
            items = DownloadLogic.Sorted(controller.Store.Items());
            controller.Store.Changed += OnStoreChanged;
            controller.LastErrorChanged += OnErrorChanged;
        }

        public void Dispose()
        {
            controller.Store.Changed -= OnStoreChanged;
            controller.LastErrorChanged -= OnErrorChanged;
        }

        void OnStoreChanged() => Refresh();
        void OnErrorChanged() => Notify(nameof(Error));


        public void Refresh()
        {
            Items = DownloadLogic.Sorted(controller.Store.Items());
            Notify(nameof(Summary));
        }

        public List<OfflineItem> Items { get => items; private set => Set(ref items, value); }

        /// <summary>The device has a network (so the line says downloads still play when it has none).</summary>
        public bool Online { get => online; set { if (Set(ref online, value)) Notify(nameof(Summary)); } }

        public string Summary => DownloadLogic.Summary(items, online);

        public string Error => controller.LastError;

        public string EmptyText => "Nothing downloaded yet. Open a film or an episode and choose Download.";

        /// <summary>The words on the confirm dialog for an item.</summary>
        public static string ConfirmTitle(OfflineItem i) => i.Done ? "Remove from this device?" : "Cancel this download?";
        public static string ConfirmAction(OfflineItem i) => i.Done ? "Remove" : "Cancel download";

        /// <summary>"Title  S01 E02" under the dialog's heading.</summary>
        public static string Describe(OfflineItem i) => string.Join("  ", new[] { i.Title, i.Subtitle }.Where(s => !string.IsNullOrWhiteSpace(s)));

        /// <summary>Quality, size, runtime and watched, in one line.</summary>
        public static string Meta(OfflineItem i)
        {
            var parts = new List<string> { DownloadLogic.Label(i.Quality) };
            if (i.SizeBytes > 0) parts.Add(DownloadLogic.Size(i.SizeBytes));
            if (i.DurationMs > 0) parts.Add(Runtime(i.DurationMs.Value));
            if (i.Played) parts.Add("Watched");
            return string.Join(" · ", parts.Where(p => p.Length > 0));
        }

        static string Runtime(long ms)
        {
            var minutes = (int)(ms / 60000);
            return minutes >= 60 ? minutes / 60 + "h " + minutes % 60 + "m" : minutes + "m";
        }

        /// <summary>How far through a finished download the viewer is (0 when not started or watched).</summary>
        public static double Watched(OfflineItem i) =>
            i.Done && i.DurationMs > 0 && i.PositionMs > 0 && !i.Played ? Math.Max(0, Math.Min(1, (double)i.PositionMs / i.DurationMs.Value)) : 0;

        public void Remove(string jobId) => controller.Remove(jobId);
        public void Retry(string jobId) => controller.Retry(jobId);
    }
}
