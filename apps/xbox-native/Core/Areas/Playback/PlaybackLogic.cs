// Playback logic with no UI and no network: resume position, skip buttons, trickplay tiles,
// chapters, versions and subtitle timing.
// Ported from apps/android .../data/Logic.kt (PlaybackLogic), Logic2.kt (MarkerLogic, TrickplayLogic),
// Logic4.kt (ChapterLogic, absoluteUrl), util/Versions.kt, util/SubtitleTiming.kt and
// apps/apple .../PlaybackExtras.swift, PlaybackPlanner.swift.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Tachyon.Core.Playback
{
    public static class PlaybackLogic
    {
        /// <summary>How often a playing player tells the server where it is (also sent on pause).</summary>
        public const long ProgressIntervalMs = 5_000;
        public const long NextPromptBeforeEndMs = 20_000;
        public const int CountdownSeconds = 10;

        public static bool ShouldPromptNext(long positionMs, long durationMs, bool hasNext) =>
            hasNext && durationMs > 0 && durationMs - positionMs <= NextPromptBeforeEndMs;

        /// <summary>A position moved by delta, never before the start or past the end.</summary>
        public static long Seek(long positionMs, long deltaMs, long durationMs) =>
            Math.Max(0L, durationMs > 0 ? Math.Min(positionMs + deltaMs, durationMs) : positionMs + deltaMs);

        /// <summary>Resume position: ignore tiny leftovers at the start and the last seconds of an item.</summary>
        public static long ResumeAt(long startMs, long? durationMs)
        {
            if (startMs < 5_000) return 0;
            if (durationMs.HasValue && durationMs.Value > 0 && durationMs.Value - startMs < 15_000) return 0;
            return startMs;
        }

        public static double Fraction(long positionMs, long durationMs) =>
            durationMs <= 0 ? 0 : Math.Min(1, Math.Max(0, (double)positionMs / durationMs));
    }

    /// <summary>The contextual button shown while playing.</summary>
    public enum SkipKind { None, SkipIntro, SkipCredits, NextEpisode }

    public struct SkipAction
    {
        public SkipKind Kind { get; }
        /// <summary>Where Skip Intro / Skip Credits seek to; null for Next Episode or an unknown end.</summary>
        public long? ToMs { get; }

        public SkipAction(SkipKind kind, long? toMs) { Kind = kind; ToMs = toMs; }

        public static readonly SkipAction None = new SkipAction(SkipKind.None, null);
        public bool IsNone => Kind == SkipKind.None;

        public string Label
        {
            get
            {
                switch (Kind)
                {
                    case SkipKind.SkipIntro: return "Skip Intro";
                    case SkipKind.SkipCredits: return "Skip Credits";
                    case SkipKind.NextEpisode: return "Next Episode";
                    default: return "";
                }
            }
        }
    }

    /// <summary>Skip intro / skip credits / next episode decisions from Markers.</summary>
    public static class MarkerLogic
    {
        public static bool IntroActive(Markers m, long positionMs)
        {
            if (m == null || !m.IntroStartMs.HasValue || !m.IntroEndMs.HasValue) return false;
            long s = m.IntroStartMs.Value, e = m.IntroEndMs.Value;
            return e > s && positionMs >= s && positionMs < e - 1_000;
        }

        /// <summary>The earliest a credits roll can plausibly start (docs/api.md, "Markers"): 40 minutes or longer, the last quarter and at most 20 minutes from the end; shorter, the last fifth and at most 5 minutes from the end.</summary>
        public static long EarliestCreditsMs(long durationMs) =>
            durationMs >= 40 * 60_000L
                ? Math.Max(durationMs * 3 / 4, durationMs - 20 * 60_000L)
                : Math.Max(durationMs * 4 / 5, durationMs - 5 * 60_000L);

        /// <summary>A credits marker the length allows; an unknown length can't be checked and passes.</summary>
        public static bool CreditsPlausible(long creditsStartMs, long durationMs) =>
            durationMs <= 0 || (creditsStartMs >= EarliestCreditsMs(durationMs) && creditsStartMs < durationMs);

        /// <summary>Credits have started (and the item is not yet over). A marker too early to be credits is ignored.</summary>
        public static bool CreditsActive(Markers m, long positionMs, long durationMs)
        {
            if (m == null || !m.CreditsStartMs.HasValue) return false;
            if (!CreditsPlausible(m.CreditsStartMs.Value, durationMs)) return false;
            return positionMs >= m.CreditsStartMs.Value && (durationMs <= 0 || positionMs < durationMs - 500);
        }

        /// <summary>Where "Skip credits" goes: the end, or null (nothing to skip to) when the duration is unknown.</summary>
        public static long? CreditsSkipTarget(long durationMs) => durationMs > 0 ? durationMs - 100 : (long?)null;

        /// <summary>The next-episode card shows once credits start, else in the last NextPromptBeforeEndMs.</summary>
        public static bool PromptNext(Markers m, long positionMs, long durationMs, bool hasNext)
        {
            if (!hasNext) return false;
            if (CreditsActive(m, positionMs, durationMs)) return true;
            return PlaybackLogic.ShouldPromptNext(positionMs, durationMs, true);
        }

        /// <summary>Which button, if any, belongs at positionMs (same order as the web and Apple players).</summary>
        public static SkipAction ActionAt(Markers m, long positionMs, long durationMs, bool hasNext)
        {
            if (IntroActive(m, positionMs)) return new SkipAction(SkipKind.SkipIntro, m.IntroEndMs);
            if (CreditsActive(m, positionMs, durationMs))
                return hasNext ? new SkipAction(SkipKind.NextEpisode, null) : (CreditsSkipTarget(durationMs).HasValue ? new SkipAction(SkipKind.SkipCredits, CreditsSkipTarget(durationMs)) : SkipAction.None);
            if (PromptNext(m, positionMs, durationMs, hasNext) && positionMs > 0) return new SkipAction(SkipKind.NextEpisode, null);
            return SkipAction.None;
        }
    }

    /// <summary>A thumbnail's place in a sheet, in pixels.</summary>
    public struct TrickTile
    {
        public int Sheet, X, Y, W, H;
        public TrickTile(int sheet, int x, int y, int w, int h) { Sheet = sheet; X = x; Y = y; W = w; H = h; }
    }

    /// <summary>Which thumbnail of which sheet shows a position (docs/api.md, "Trickplay").</summary>
    public static class TrickplayLogic
    {
        public static TrickTile? Tile(TrickplayManifest m, long positionMs)
        {
            if (m == null || m.IntervalMs <= 0 || m.Columns <= 0 || m.Rows <= 0 || m.ThumbCount <= 0) return null;
            var i = (int)Math.Min(m.ThumbCount - 1, Math.Max(0L, positionMs) / m.IntervalMs);
            var perSheet = m.Columns * m.Rows;
            var within = i % perSheet;
            return new TrickTile(i / perSheet, (within % m.Columns) * m.TileWidth, (within / m.Columns) * m.TileHeight, m.TileWidth, m.TileHeight);
        }

        public static string SheetUrl(TrickplayManifest m, int sheet) => m.SheetUrl.Replace("{n}", sheet.ToString(CultureInfo.InvariantCulture));
    }

    public static class ChapterLogic
    {
        /// <summary>The chapter playing at ms, or -1.</summary>
        public static int At(IList<Chapter> chapters, long ms)
        {
            for (var i = chapters.Count - 1; i >= 0; i--) if (chapters[i].StartMs <= ms) return i;
            return -1;
        }

        /// <summary>A chapter's name, numbered when it has none.</summary>
        public static string Name(Chapter c, int i) => string.IsNullOrWhiteSpace(c.Title) ? "Chapter " + (i + 1) : c.Title.Trim();

        /// <summary>Tick positions (0..1 of the duration) for chapter starts, skipping the first at 0.</summary>
        public static List<double> Ticks(IList<Chapter> chapters, long durMs)
        {
            if (chapters == null || chapters.Count == 0 || durMs <= 0) return new List<double>();
            return chapters.Select(c => (double)c.StartMs / durMs).Where(t => t > 0.005 && t < 0.995).ToList();
        }

        /// <summary>"Chapter name" for the scrub tooltip at ms, or null with no chapters.</summary>
        public static string LabelAt(IList<Chapter> chapters, long ms)
        {
            var i = At(chapters, ms);
            return i >= 0 ? Name(chapters[i], i) : null;
        }
    }

    /// <summary>Version picker helpers; mirrors web/src/lib/versions.ts.</summary>
    public static class VersionLogic
    {
        public class Group
        {
            public string Edition { get; set; }
            public List<MediaVersion> Versions { get; set; }
            public string Name => EditionName(Edition);
        }

        /// <summary>"4K HDR10 · Remux · Atmos · 58.2 GB" for a picker row.</summary>
        public static string Text(MediaVersion v) => v.Label + " · " + Bytes(v.Size, 1);

        /// <summary>The version the server plays by default, else the first (they come best first).</summary>
        public static MediaVersion Default(IList<MediaVersion> versions) => versions.FirstOrDefault(v => v.Preferred) ?? versions.FirstOrDefault();

        /// <summary>The picked file when it is still one of versions, else the default one.</summary>
        public static MediaVersion Resolve(IList<MediaVersion> versions, string picked) => versions.FirstOrDefault(v => v.FileId == picked) ?? Default(versions);

        /// <summary>Editions present, in order of first appearance (null is the unlabelled cut).</summary>
        public static List<string> Editions(IList<MediaVersion> versions) => versions.Select(v => v.Edition).Distinct().ToList();

        public static string EditionName(string edition) => edition ?? "Standard";

        public static List<Group> GroupByEdition(IList<MediaVersion> versions) =>
            Editions(versions).Select(e => new Group { Edition = e, Versions = versions.Where(v => v.Edition == e).ToList() }).ToList();

        /// <summary>Decimal units like the web app: 58_200_000_000 -> "58.2 GB".</summary>
        public static string Bytes(long n, int digits = 2)
        {
            if (n <= 0) return "0 B";
            var units = new[] { "B", "KB", "MB", "GB", "TB", "PB" };
            double v = n;
            var i = 0;
            while (v >= 1000 && i < units.Length - 1) { v /= 1000; i++; }
            return i == 0 ? ((long)v).ToString(CultureInfo.InvariantCulture) + " B" : v.ToString("F" + digits, CultureInfo.InvariantCulture) + " " + units[i];
        }
    }

    /// <summary>Subtitle timing: how far Earlier/Later move them, and how an offset reads.</summary>
    public static class SubtitleTiming
    {
        public const int Step = 250;
        const int Max = 60_000;

        /// <summary>0 resets; otherwise moves by `by` ms, within a minute either way.</summary>
        public static int Nudge(int current, int by) => by == 0 ? 0 : Math.Max(-Max, Math.Min(Max, current + by));

        /// <summary>"in sync", "0.25 s later", "1 s earlier".</summary>
        public static string Label(int ms)
        {
            if (ms == 0) return "in sync";
            var n = (Math.Abs(ms) / 1000m).ToString("0.###", CultureInfo.InvariantCulture);
            return ms > 0 ? n + " s later" : n + " s earlier";
        }

        /// <summary>The time to look cues up at, for a picture at positionMs with the offset applied (later = cues appear later).</summary>
        public static long CueTime(long positionMs, int offsetMs) => positionMs - offsetMs;
    }

    /// <summary>Server addresses for media: absolute, and with the token where the player cannot send a header.</summary>
    public static class MediaUrls
    {
        /// <summary>"/api/v1/..." becomes "https://host/api/v1/..."; with a token it is added unless the address already has one.</summary>
        public static string Absolute(string url, string origin, string token = null)
        {
            if (string.IsNullOrEmpty(url)) return url;
            Uri u;
            var isAbsolute = url.StartsWith("http://", StringComparison.OrdinalIgnoreCase) || url.StartsWith("https://", StringComparison.OrdinalIgnoreCase);
            if (isAbsolute)
            {
                if (!Uri.TryCreate(url, UriKind.Absolute, out u)) return url;
            }
            else
            {
                Uri b;
                if (!Uri.TryCreate((origin ?? "").TrimEnd('/') + "/", UriKind.Absolute, out b)) return url;
                if (!Uri.TryCreate(b, url, out u)) return url;
            }
            var s = u.AbsoluteUri;
            // The sign-in token belongs to the person's own server: an address on another host or port never gets it.
            if (string.IsNullOrEmpty(token) || !IsOwnServer(u, origin) || u.Query.IndexOf("token=", StringComparison.Ordinal) >= 0) return s;
            return s + (u.Query.Length > 0 ? "&" : "?") + "token=" + Uri.EscapeDataString(token);
        }

        /// <summary>True when the address is on the same host and port as the server (so the token may go with it).</summary>
        public static bool IsOwnServer(string url, string origin)
        {
            Uri u;
            if (!Uri.TryCreate(url ?? "", UriKind.Absolute, out u)) return false;
            return IsOwnServer(u, origin);
        }

        static bool IsOwnServer(Uri u, string origin)
        {
            Uri o;
            if (!Uri.TryCreate((origin ?? "").Trim(), UriKind.Absolute, out o)) return false;
            return string.Equals(o.Host, u.Host, StringComparison.OrdinalIgnoreCase) && o.Port == u.Port;
        }

        /// <summary>
        /// What to load for a session: HLS sessions are credentialed by their id (no token); a direct address needs the token.
        /// </summary>
        public static string Source(PlaySession s, string origin, string token) =>
            s.IsHls ? Absolute(s.HlsUrl, origin) : Absolute(s.Url, origin, token);
    }

    /// <summary>The plan for a session: what the engine opens and how.</summary>
    public class PlaybackPlan
    {
        public string Url { get; set; }
        public bool IsHls { get; set; }
        /// <summary>Set when the file cannot be played here at all; the message says why in plain words.</summary>
        public string Unsupported { get; set; }
        public bool Ok => Unsupported == null;
    }

    public static class PlaybackPlanner
    {
        /// <summary>Containers Media Foundation opens directly on Xbox and Windows.</summary>
        static readonly string[] DirectContainers = { "mp4", "m4v", "mov", "mkv", "ts", "webm" };

        public static PlaybackPlan Plan(PlaySession s, string origin, string token)
        {
            if (s.IsHls) return new PlaybackPlan { Url = MediaUrls.Absolute(s.HlsUrl, origin), IsHls = true };
            var container = (s.Container ?? "other").ToLowerInvariant();
            if (container != "other" && !DirectContainers.Contains(container))
                return new PlaybackPlan { Unsupported = "This file is a " + container.ToUpperInvariant() + " file, which this device cannot play directly, and the server did not offer a converted stream." };
            var url = MediaUrls.Absolute(s.Url, origin, token);
            if (string.IsNullOrEmpty(url)) return new PlaybackPlan { Unsupported = "The server returned an invalid stream address." };
            return new PlaybackPlan { Url = url, IsHls = url.IndexOf(".m3u8", StringComparison.OrdinalIgnoreCase) >= 0 };
        }
    }

    /// <summary>
    /// The player volume (0.05..1) that levels a title. Loud titles are turned down; quiet ones stay at full volume: a
    /// MediaPlayer cannot go above 1, so the server turns converted audio up itself (see crates/playback audio_level.rs)
    /// and reports the loudness it already includes.
    /// </summary>
    public static class LoudnessLogic
    {
        public static double Volume(Loudness l, bool on)
        {
            if (!on || l == null || !(l.GainDb < 0)) return 1.0;
            return Math.Max(0.05, Math.Min(1.0, Math.Pow(10, l.GainDb / 20)));
        }
    }
}
