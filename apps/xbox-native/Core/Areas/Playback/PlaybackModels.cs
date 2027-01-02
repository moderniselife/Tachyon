// Playback models: what POST /titles/{id}/play and its neighbours send and return.
// Decoding is tolerant: unknown fields are ignored and missing ones keep their defaults.
// Ported from apps/android .../data/Models.kt, Models2.kt (PlayQueue), Models4.kt (Chapter, subtitles).
using System.Collections.Generic;
using Newtonsoft.Json;

namespace Tachyon.Core.Playback
{
    /// <summary>The part of a title card the player needs (the server's TitleCard has more).</summary>
    public class PlayItem
    {
        public string Id { get; set; } = "";
        public string Kind { get; set; } = "movie";
        public string Title { get; set; } = "";
        public int? Year { get; set; }
        public string ShowId { get; set; }
        public string ShowTitle { get; set; }
        public int? SeasonNumber { get; set; }
        public int? EpisodeNumber { get; set; }
        /// <summary>"S01 E02".</summary>
        public string Code { get; set; }
        public long? DurationMs { get; set; }
        public long? PositionMs { get; set; }
        public double? Progress { get; set; }

        /// <summary>"Show: Episode" or the film's name.</summary>
        public string DisplayTitle => string.IsNullOrEmpty(ShowTitle) ? Title : ShowTitle + ": " + Title;
    }

    public class PlayTrack
    {
        public int Index { get; set; }
        /// <summary>video | audio | subtitle</summary>
        public string Type { get; set; } = "";
        public string Codec { get; set; } = "";
        public string Language { get; set; }
        public string Title { get; set; }
        [JsonProperty("default")] public bool IsDefault { get; set; }
        /// <summary>"ai-dub" for dubbed audio the server makes (a rendition of the stream's audio group), else null.</summary>
        public string Generated { get; set; }
        /// <summary>"pending" or "ready", for generated tracks.</summary>
        public string State { get; set; }
        [JsonIgnore] public bool IsDub => Generated == "ai-dub";
    }

    public class VideoInfo
    {
        public string Codec { get; set; } = "";
        public int? Width { get; set; }
        public int? Height { get; set; }
        public int? BitrateKbps { get; set; }
    }

    /// <summary>Millisecond positions; each is null when unknown.</summary>
    public class Markers
    {
        public long? IntroStartMs { get; set; }
        public long? IntroEndMs { get; set; }
        public long? CreditsStartMs { get; set; }
    }

    /// <summary>One thumbnail every IntervalMs, row by row in Columns x Rows sheets.</summary>
    public class TrickplayManifest
    {
        public long IntervalMs { get; set; }
        public int TileWidth { get; set; }
        public int TileHeight { get; set; }
        public int Columns { get; set; }
        public int Rows { get; set; }
        public int ThumbCount { get; set; }
        public int SheetCount { get; set; }
        /// <summary>".../titles/{id}/trickplay/{n}.jpg": replace {n}; the address needs the token.</summary>
        public string SheetUrl { get; set; } = "";
    }

    public class SubtitleTrack
    {
        public int Index { get; set; }
        /// <summary>Three-letter code ("eng") or two ("en").</summary>
        public string Language { get; set; }
        public string Title { get; set; }
        public string Codec { get; set; } = "";
        /// <summary>The track as WebVTT, whatever the source codec was.</summary>
        public string Url { get; set; } = "";
        public bool External { get; set; }
        public bool Forced { get; set; }
        [JsonProperty("default")] public bool IsDefault { get; set; }
        /// <summary>"ai-transcription" or "ai-translation" for generated tracks.</summary>
        public string Generated { get; set; }
        /// <summary>"pending" or "ready", for generated tracks.</summary>
        public string State { get; set; }
    }

    public class Chapter
    {
        public long StartMs { get; set; }
        public long EndMs { get; set; }
        public string Title { get; set; }
    }

    public class Loudness
    {
        public double IntegratedLufs { get; set; }
        public double TruePeakDb { get; set; }
        public double GainDb { get; set; }
    }

    /// <summary>One playable copy (file) of a movie or episode.</summary>
    public class MediaVersion
    {
        public string FileId { get; set; } = "";
        public string Label { get; set; } = "";
        public string Edition { get; set; }
        public string Source { get; set; }
        public string Storage { get; set; } = "";
        public long Size { get; set; }
        public int Score { get; set; }
        public int? Resolution { get; set; }
        public string Hdr { get; set; }
        public string VideoCodec { get; set; }
        public int? AudioChannels { get; set; }
        public bool Atmos { get; set; }
        public int? BitrateKbps { get; set; }
        /// <summary>The version the server plays when the client names none.</summary>
        public bool Preferred { get; set; }
    }

    public class PlaySession
    {
        public string Id { get; set; } = "";
        public PlayItem Title { get; set; } = new PlayItem();
        public string Url { get; set; } = "";
        public string Mime { get; set; } = "video/mp4";
        public string Container { get; set; } = "other";
        public long StartMs { get; set; }
        public long? DurationMs { get; set; }
        public bool Ready { get; set; }
        public List<PlayTrack> Tracks { get; set; } = new List<PlayTrack>();
        public VideoInfo Video { get; set; }
        public string SourceLabel { get; set; } = "";
        public PlayItem Next { get; set; }
        /// <summary>direct | remux | transcode</summary>
        public string Method { get; set; } = "direct";
        public string HlsUrl { get; set; }
        public List<string> Reasons { get; set; } = new List<string>();
        /// <summary>One plain sentence about what is being converted and why; null when nothing is (and from older servers).</summary>
        public string Note { get; set; }
        public List<SubtitleTrack> Subtitles { get; set; } = new List<SubtitleTrack>();
        public Markers Markers { get; set; }
        public TrickplayManifest Trickplay { get; set; }
        /// <summary>The file being played (one of Versions).</summary>
        public string FileId { get; set; }
        public List<MediaVersion> Versions { get; set; } = new List<MediaVersion>();
        public List<Chapter> Chapters { get; set; } = new List<Chapter>();
        public Loudness Loudness { get; set; }
        /// <summary>The picture quality that plays and what else is on offer; null from an older server or for a file sent as it is.</summary>
        public PlayQuality Quality { get; set; }

        /// <summary>HLS whenever the server did not choose direct play.</summary>
        [JsonIgnore] public bool IsHls => Method != "direct" && !string.IsNullOrWhiteSpace(HlsUrl);
        [JsonIgnore] public string PlaybackUrl => IsHls ? HlsUrl : Url;
        [JsonIgnore] public IEnumerable<PlayTrack> AudioTracks { get { foreach (var t in Tracks) if (t.Type == "audio" && !t.IsDub) yield return t; } }
        /// <summary>The dubbed audio tracks (index 5000: the original underneath, 5001: voices only); empty when the stream offers none.</summary>
        [JsonIgnore] public IEnumerable<PlayTrack> DubTracks { get { foreach (var t in Tracks) if (t.Type == "audio" && t.IsDub) yield return t; } }
    }

    /// <summary>Sent with POST /titles/{id}/play: what this device can play.</summary>
    public class DeviceProfile
    {
        public List<string> Containers { get; set; } = new List<string>();
        public List<string> VideoCodecs { get; set; } = new List<string>();
        public List<string> AudioCodecs { get; set; } = new List<string>();
        public int MaxHeight { get; set; }
        public bool Hdr { get; set; }
        public List<string> Subtitles { get; set; } = new List<string>();
        public bool Hls { get; set; }
        /// <summary>
        /// 10-bit, 4:2:2 and 4:4:4 H.264 must be converted: Windows says it supports them (they are "H.264" too), then the
        /// decoder fails or shows nothing.
        /// </summary>
        public bool HardwareH264Only { get; set; }
        /// <summary>
        /// 2 = "play me stereo": the server mixes surround down itself and keeps voices at full level (a player's own
        /// downmix makes them about 8 dB quieter). Null keeps surround as it is.
        /// </summary>
        public int? MaxAudioChannels { get; set; }
    }

    public class PlayRequest
    {
        public DeviceProfile Profile { get; set; }
        public int? AudioIndex { get; set; }
        public int? SubtitleIndex { get; set; }
        public long? StartMs { get; set; }
        /// <summary>Play exactly this version instead of the best one.</summary>
        public string FileId { get; set; }
        /// <summary>auto, original, high, medium or low; null is the original.</summary>
        public string Quality { get; set; }
        /// <summary>Set when following the server's advice to step down (its cause).</summary>
        public string QualityReason { get; set; }
    }

    public class ProgressBody
    {
        public long PositionMs { get; set; }
        public bool Paused { get; set; }
    }

    public class StopBody
    {
        public long PositionMs { get; set; }
    }

    public class PlayQueue
    {
        public string Id { get; set; } = "";
        public int Index { get; set; }
        public int Count { get; set; }
        public bool Shuffle { get; set; }
        public List<PlayItem> Items { get; set; } = new List<PlayItem>();
    }

    public class QueueStep
    {
        public int Index { get; set; }
        public int Count { get; set; }
        /// <summary>The entry to play; null past either end.</summary>
        public PlayItem Item { get; set; }
    }

    /// <summary>Body of POST /queues: exactly one source.</summary>
    public class QueueRequest
    {
        public string PlaylistId { get; set; }
        public string CollectionId { get; set; }
        public string TitleId { get; set; }
        public List<string> TitleIds { get; set; }
        public bool? Shuffle { get; set; }
        public string StartTitleId { get; set; }
        public string StartItemId { get; set; }
    }

    public class SubtitleHit
    {
        public long OsFileId { get; set; }
        public string Language { get; set; } = "";
        public string Release { get; set; } = "";
        public long Downloads { get; set; }
        public bool HearingImpaired { get; set; }
        public bool MachineTranslated { get; set; }
        public bool AiTranslated { get; set; }
        public bool Trusted { get; set; }
        public double? Fps { get; set; }
        /// <summary>"OpenSubtitles", "SubDL", "Gestdown" or "SubSource"; null from older servers.</summary>
        public string Provider { get; set; }
    }

    class SubtitleHits { public List<SubtitleHit> Items { get; set; } = new List<SubtitleHit>(); }

    public class SubtitleDownloadBody
    {
        public long OsFileId { get; set; }
        public string Language { get; set; }
        public string FileId { get; set; }
        public string Label { get; set; }
    }

    /// <summary>`saved` is a flag or a count and `resetTime` a timestamp: kept loose, callers only need the call to succeed.</summary>
    public class SubtitleDownloadResult
    {
        public Newtonsoft.Json.Linq.JToken Saved { get; set; }
        public int? Remaining { get; set; }
        public Newtonsoft.Json.Linq.JToken ResetTime { get; set; }
    }
}
