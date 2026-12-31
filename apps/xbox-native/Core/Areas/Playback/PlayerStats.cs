// "Stats for nerds" in the player: what is playing, how it is delivered and how it is going.
// No UI and no network, so it is tested on any machine. Ported from apps/android .../util/PlaybackStats.kt (the same lines
// in the same order). Nothing here is a web address, a token or a host name.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Tachyon.Core.Playback
{
    /// <summary>Averages what the player downloaded over the last few seconds (bytes, and how long each piece took).</summary>
    public sealed class ThroughputMeter
    {
        sealed class Piece { public long At; public long Bytes; public long Ms; }
        readonly Queue<Piece> pieces = new Queue<Piece>();
        readonly long windowMs;

        public ThroughputMeter(long windowMs = 10_000) { this.windowMs = windowMs; }

        public void Add(long bytes, long loadMs, long now)
        {
            if (bytes <= 0 || loadMs <= 0) return;
            pieces.Enqueue(new Piece { At = now, Bytes = bytes, Ms = loadMs });
            Trim(now);
        }

        /// <summary>Bits per second while downloading, or null before anything arrived.</summary>
        public long? BitsPerSecond(long now)
        {
            Trim(now);
            long bytes = 0, ms = 0;
            foreach (var p in pieces) { bytes += p.Bytes; ms += p.Ms; }
            return ms > 0 ? (long?)(bytes * 8 * 1000 / ms) : null;
        }

        public void Reset() { pieces.Clear(); }

        void Trim(long now) { while (pieces.Count > 0 && now - pieces.Peek().At > windowMs) pieces.Dequeue(); }
    }

    /// <summary>Counts the times playback ran dry after it had started, and how long each lasted.</summary>
    public sealed class StallCounter
    {
        long total;
        long? since;
        public int Count { get; private set; }

        public void Begin(long now) { if (since == null) { since = now; Count++; } }
        public void End(long now) { if (since != null) { total += now - since.Value; since = null; } }
        public long TotalAt(long now) { return total + (since != null ? now - since.Value : 0); }
        public void Reset() { total = 0; since = null; Count = 0; }
    }

    /// <summary>What the player measures live. Each field is null when this player cannot tell.</summary>
    public sealed class LiveStats
    {
        public string PlayerName = "";
        public int? VideoWidth, VideoHeight;
        public long? LevelBps, ThroughputBps, EstimateBps;
        public long BufferAheadMs;
        public int Stalls;
        public long StalledMs;
        public string LastError;
        public string Subtitle;
        public string App = "";
        public string Device = "";
        public string Screen;
        /// <summary>What the console sends the TV (HDMI mode), when Windows says; the app itself usually draws at 1920×1080.</summary>
        public string Output;
    }

    public sealed class StatSection
    {
        public string Title;
        public List<KeyValuePair<string, string>> Rows = new List<KeyValuePair<string, string>>();
        public void Add(string k, string v) { Rows.Add(new KeyValuePair<string, string>(k, v)); }
    }

    public static class PlayerStats
    {
        const string Dash = "–";

        /// <summary>`12.4 Mbps`, `850 kbps`, or a dash when unknown.</summary>
        public static string Rate(long? bps)
        {
            if (bps == null || bps <= 0) return Dash;
            if (bps >= 1_000_000) return (bps.Value / 1_000_000.0).ToString("0.0", CultureInfo.InvariantCulture) + " Mbps";
            return (bps.Value / 1000).ToString(CultureInfo.InvariantCulture) + " kbps";
        }

        /// <summary>1 is mono, 2 stereo, 6 is 5.1, 8 is 7.1.</summary>
        public static string Channels(int n)
        {
            if (n == 1) return "mono";
            if (n == 2) return "stereo";
            if (n >= 3) return (n - 1).ToString(CultureInfo.InvariantCulture) + ".1";
            return n.ToString(CultureInfo.InvariantCulture) + " ch";
        }

        /// <summary>The first characters of a session id: enough to quote in a report, not enough to use.</summary>
        public static string ShortSession(string id)
        {
            return new string((id ?? "").Where(char.IsLetterOrDigit).Take(8).ToArray());
        }

        public static string Seconds(long ms) { return (ms / 1000.0).ToString("0.0", CultureInfo.InvariantCulture) + " s"; }

        /// <summary>Seconds of video loaded ahead of the playhead, from the ranges the player has (start and end in ms).</summary>
        public static long BufferAheadMs(IEnumerable<KeyValuePair<long, long>> ranges, long atMs)
        {
            foreach (var r in ranges)
                if (atMs >= r.Key - 250 && atMs <= r.Value) return Math.Max(0, r.Value - atMs);
            return 0;
        }

        static string Codec(string c)
        {
            switch ((c ?? "").ToLowerInvariant())
            {
                case "hevc": case "h265": return "HEVC";
                case "h264": case "avc": return "H.264";
                default: return (c ?? "").ToUpperInvariant();
            }
        }

        public static List<StatSection> Sections(PlaySession s, LiveStats live)
        {
            var t = s.Title ?? new PlayItem();
            var ver = s.Versions.FirstOrDefault(v => v.FileId == s.FileId);
            var w = live.VideoWidth ?? (s.Video == null ? null : s.Video.Width);
            var h = live.VideoHeight ?? (s.Video == null ? null : s.Video.Height);
            var res = w != null && h != null ? w.Value.ToString(CultureInfo.InvariantCulture) + "×" + h.Value.ToString(CultureInfo.InvariantCulture) : null;
            var vcodec = s.Video != null && !string.IsNullOrWhiteSpace(s.Video.Codec) ? Codec(s.Video.Codec) : null;
            var audio = s.Tracks.Where(x => x.Type == "audio" && !x.IsDub).ToList();
            var a = audio.FirstOrDefault(x => x.IsDefault) ?? audio.FirstOrDefault();
            var aparts = new List<string>();
            if (a != null && !string.IsNullOrWhiteSpace(a.Codec)) aparts.Add(Codec(a.Codec));
            if (a != null && !string.IsNullOrWhiteSpace(a.Language) && !string.Equals(a.Language, "und", StringComparison.OrdinalIgnoreCase)) aparts.Add(a.Language.ToUpperInvariant());
            if (ver != null && ver.AudioChannels != null) aparts.Add(Channels(ver.AudioChannels.Value));
            if (ver != null && ver.Atmos) aparts.Add("Atmos");

            var what = new StatSection { Title = "What is playing" };
            var episode = !string.IsNullOrEmpty(t.ShowTitle);
            what.Add("Title", episode ? (t.ShowTitle + (string.IsNullOrEmpty(t.Code) ? "" : " " + t.Code)) : t.Title);
            if (ver != null) what.Add("Version", ver.Label);
            what.Add("Container", s.Container == "other" || string.IsNullOrEmpty(s.Container) ? Dash : s.Container.ToUpperInvariant());
            var video = string.Join(" · ", new[] { vcodec, res }.Where(x => !string.IsNullOrEmpty(x)));
            what.Add("Video", video.Length == 0 ? Dash : video);
            if (ver != null && !string.IsNullOrEmpty(ver.Hdr)) what.Add("HDR", ver.Hdr.ToUpperInvariant());
            if (s.Video != null && s.Video.BitrateKbps > 0) what.Add("Source bitrate", Rate(s.Video.BitrateKbps.Value * 1000L));
            what.Add("Audio", aparts.Count == 0 ? Dash : string.Join(" · ", aparts));
            what.Add("Subtitles", string.IsNullOrEmpty(live.Subtitle) ? "Off" : live.Subtitle);

            var how = new StatSection { Title = "How it is delivered" };
            string method;
            if (s.Method == "remux") method = "Direct stream";
            else if (s.Method == "transcode") method = "Transcode";
            else method = "Direct play" + (s.Container != "other" && !string.IsNullOrEmpty(s.Container) ? " · " + s.Container.ToUpperInvariant() : "");
            how.Add("Mode", method);
            for (var i = 0; i < s.Reasons.Count; i++) how.Add(i == 0 ? "Why" : "", s.Reasons[i]);
            how.Add("Source", string.IsNullOrWhiteSpace(s.SourceLabel) ? Dash : s.SourceLabel);
            how.Add("Session", ShortSession(s.Id));

            var going = new StatSection { Title = "How it is going" };
            going.Add("Network speed", live.ThroughputBps != null ? Rate(live.ThroughputBps) : live.EstimateBps != null ? Rate(live.EstimateBps) + " (player estimate)" : Dash);
            long? need = live.LevelBps ?? (s.Video != null && s.Video.BitrateKbps > 0 ? (long?)(s.Video.BitrateKbps.Value * 1000L) : null);
            going.Add("Stream needs", Rate(need));
            going.Add("Buffer ahead", Seconds(live.BufferAheadMs));
            going.Add("Stalls", live.Stalls > 0 ? live.Stalls.ToString(CultureInfo.InvariantCulture) + " (" + Seconds(live.StalledMs) + ")" : "0");
            going.Add("Last error", string.IsNullOrWhiteSpace(live.LastError) ? "None" : live.LastError);

            var device = new StatSection { Title = "Device" };
            device.Add("App", live.App);
            device.Add("Player", live.PlayerName);
            if (!string.IsNullOrWhiteSpace(live.Device)) device.Add("Device", live.Device);
            if (!string.IsNullOrEmpty(live.Output)) device.Add("Display output", live.Output);
            if (!string.IsNullOrEmpty(live.Screen)) device.Add("App window", live.Screen);

            return new List<StatSection> { what, how, going, device };
        }

        /// <summary>The panel as plain text.</summary>
        public static string Text(IEnumerable<StatSection> sections)
        {
            return string.Join("\n\n", sections.Select(sec =>
                sec.Title + "\n" + string.Join("\n", sec.Rows.Select(r => r.Key.Length == 0 ? "  " + r.Value : r.Key + ": " + r.Value))));
        }
    }
}
