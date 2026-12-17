using System.Collections.Generic;

namespace Tachyon.Core
{
    // Offline downloads (docs/api.md, "Offline downloads"; Android's data/Offline.kt).

    /// <summary>A text subtitle the server offers next to a download.</summary>
    public sealed class DownloadSubtitle
    {
        public int Index { get; set; }
        public string Language { get; set; }
        public string Title { get; set; }
        public string Url { get; set; } = "";
    }

    /// <summary>One server-side download job (GET /downloads).</summary>
    public sealed class ServerDownload
    {
        public string Id { get; set; } = "";
        public string TitleId { get; set; } = "";
        public string Kind { get; set; } = "movie";
        public string Title { get; set; } = "";
        public string Subtitle { get; set; }
        public Art Art { get; set; }
        public int? Year { get; set; }
        public string Quality { get; set; } = "original";
        public string RequestedQuality { get; set; } = "";
        /// <summary>queued | preparing | ready | failed</summary>
        public string State { get; set; } = "queued";
        public double Progress { get; set; }
        public long? SizeBytes { get; set; }
        public long? EstimatedBytes { get; set; }
        public long? DurationMs { get; set; }
        public string FileUrl { get; set; }
        public List<DownloadSubtitle> Subtitles { get; set; } = new List<DownloadSubtitle>();
        public string Error { get; set; }
        public string ExpiresAt { get; set; }
    }

    /// <summary>POST /titles/{id}/downloads.</summary>
    public sealed class NewDownloadBody
    {
        public string Quality { get; set; }
        public Playback.DeviceProfile Profile { get; set; }
        public string FileId { get; set; }
    }

    /// <summary>POST /titles/{id}/progress-offline.</summary>
    public sealed class OfflineProgressBody
    {
        public long PositionMs { get; set; }
        public bool Played { get; set; }
        public string At { get; set; }
    }

    /// <summary>A subtitle file kept next to a download.</summary>
    public sealed class LocalSub
    {
        public string Language { get; set; }
        public string Title { get; set; }
        public string File { get; set; }
    }

    /// <summary>Where a download is: asking the server, copying the file, or on the device.</summary>
    public static class DownloadPhase
    {
        public const string Preparing = "preparing";
        public const string Downloading = "downloading";
        public const string Done = "done";
        public const string Failed = "failed";
    }

    /// <summary>A download as the device keeps it (what the Downloads screen and the offline player read).</summary>
    public sealed class OfflineItem
    {
        public string JobId { get; set; } = "";
        public string TitleId { get; set; } = "";
        public string Kind { get; set; } = "movie";
        public string Title { get; set; } = "";
        public string Subtitle { get; set; }
        /// <summary>Artwork colours (pictures can't be loaded with no network).</summary>
        public string Bg { get; set; } = "#1A1E2A";
        public string Ink { get; set; } = "#F2F4F8";
        public string Quality { get; set; } = "original";
        public long SizeBytes { get; set; }
        public long? DurationMs { get; set; }
        public string Phase { get; set; } = DownloadPhase.Preparing;
        /// <summary>0..1 of the current phase (the server's conversion, then the copy to the device).</summary>
        public double Progress { get; set; }
        public string Error { get; set; }
        /// <summary>File name inside the downloads folder, once copied.</summary>
        public string File { get; set; }
        public List<LocalSub> SubtitleFiles { get; set; } = new List<LocalSub>();
        public long PositionMs { get; set; }
        public bool Played { get; set; }
        public long AddedAt { get; set; }

        [Newtonsoft.Json.JsonIgnore] public bool Done => Phase == DownloadPhase.Done && File != null;
        [Newtonsoft.Json.JsonIgnore] public bool Failed => Phase == DownloadPhase.Failed;

        public OfflineItem Clone() => (OfflineItem)MemberwiseClone();
    }

    /// <summary>A watch that happened offline, waiting to be sent. The newest per title wins on the server too.</summary>
    public sealed class PendingProgress
    {
        public string TitleId { get; set; } = "";
        public long PositionMs { get; set; }
        public bool Played { get; set; }
        public string At { get; set; } = "";
    }

    public sealed class OfflineIndex
    {
        public List<OfflineItem> Items { get; set; } = new List<OfflineItem>();
        public List<PendingProgress> Pending { get; set; } = new List<PendingProgress>();
    }
}
