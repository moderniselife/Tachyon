// Picture quality of a play: the person's choice and the stalls the server needs to judge the whole path
// (same rules as web/src/lib/quality.ts, apps/android .../data/QualityLogic.kt and apps/apple PlayQuality.swift).
// No UI and no network: tested on any machine.
using System;
using System.Collections.Generic;
using System.Linq;
using Tachyon.Core.PlayerUi;

namespace Tachyon.Core.Playback
{
    /// <summary>The quality a play session has (null from an older server and for a file sent as it is).</summary>
    public class PlayQuality
    {
        /// <summary>What was asked for: auto, original, high, medium or low.</summary>
        public string Setting { get; set; } = "original";
        /// <summary>What plays.</summary>
        public string Level { get; set; } = "original";
        /// <summary>The server lowered it by advice (this player followed it).</summary>
        public bool Automatic { get; set; }
        public string Reason { get; set; }
        /// <summary>A plain sentence to show when Automatic.</summary>
        public string Message { get; set; }
        public List<QualityOption> Options { get; set; } = new List<QualityOption>();
    }

    public class QualityOption
    {
        public string Id { get; set; } = "";
        public string Label { get; set; } = "";
    }

    /// <summary>The answer to POST /sessions/{id}/quality.</summary>
    public class QualityAdvice
    {
        public string Action { get; set; } = "none";
        public string Level { get; set; }
        public string Cause { get; set; }
        public string Message { get; set; }
    }

    public class QualityReport
    {
        public int Stalls { get; set; }
        public long BufferingMs { get; set; }
        public long? BandwidthKbps { get; set; }
        public long? BufferAheadMs { get; set; }
    }

    public static class PlayerQuality
    {
        public static readonly string[] Settings = { "auto", "original", "high", "medium", "low" };
        /// <summary>The menu row that sends the stream back to the original after the server lowered it.</summary>
        public const string BackToOriginal = "back";

        /// <summary>Anything unknown is Auto, the default.</summary>
        public static string Parse(string v) { return v != null && Settings.Contains(v) ? v : "auto"; }

        /// <summary>What is chosen for a session: Auto when the server lowered it by itself, else what was asked for.</summary>
        public static string Chosen(PlayQuality q) { return q == null || q.Automatic ? "auto" : Parse(q.Setting); }

        /// <summary>Whether the server may advise on this session: Auto, or one it already lowered.</summary>
        public static bool Advisable(PlayQuality q) { return q != null && (q.Setting == "auto" || q.Automatic); }

        /// <summary>The Quality menu: the way back (when lowered), Auto, then the levels the server offers for this file.</summary>
        public static List<MenuRow> Rows(PlayQuality q)
        {
            var rows = new List<MenuRow>();
            if (q == null) return rows;
            var chosen = Chosen(q);
            if (q.Automatic) rows.Add(new MenuRow { Id = BackToOriginal, Label = "Back to original quality" });
            rows.Add(new MenuRow { Id = "auto", Label = "Auto: original unless it can't keep up", Selected = chosen == "auto" });
            foreach (var o in q.Options) rows.Add(new MenuRow { Id = o.Id, Label = o.Label, Selected = chosen == o.Id });
            return rows;
        }

        /// <summary>The line over the picture while the quality is lowered (the server's sentence, or its offer to go back).</summary>
        public static string Line(PlayQuality q, string raiseOffer)
        {
            if (q == null || !q.Automatic) return null;
            return raiseOffer ?? q.Message ?? "Playing in lower quality to keep it smooth.";
        }
    }

    /// <summary>Running totals of the stalls in one play session (the server wants totals, not events).</summary>
    public sealed class StallMeter
    {
        /// <summary>A freeze shorter than this is a hiccup, not a stall.</summary>
        public const long MinMs = 1500;
        long? since;
        public int Stalls { get; private set; }
        public long BufferingMs { get; private set; }

        public void Begin(long now) { if (since == null) since = now; }

        /// <summary>Playback paused, a seek, or a restart: a freeze in progress is not a stall.</summary>
        public void Cancel() { since = null; }

        public void Reset() { since = null; Stalls = 0; BufferingMs = 0; }

        /// <summary>The picture moves again. True when that was a stall (long enough to count).</summary>
        public bool End(long now)
        {
            if (since == null) return false;
            var ms = now - since.Value;
            since = null;
            if (ms < MinMs) return false;
            Stalls++;
            BufferingMs += ms;
            return true;
        }

        /// <summary>Totals including a stall still going on, once it is long enough.</summary>
        public void Totals(long now, out int stalls, out long bufferingMs)
        {
            stalls = Stalls; bufferingMs = BufferingMs;
            if (since == null) return;
            var ms = now - since.Value;
            if (ms >= MinMs) { stalls++; bufferingMs += ms; }
        }
    }
}
