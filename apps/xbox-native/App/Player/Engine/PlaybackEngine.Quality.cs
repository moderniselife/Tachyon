// Picture quality while playing: the stalls and the line estimate go to the server (POST /sessions/{id}/quality), which
// judges the whole path and may advise a step down; a pick in the Quality menu is remembered on this console.
// The rules are Tachyon.Core.Playback.PlayerQuality / StallMeter (tested); this file only connects them to the player.
// UNVERIFIED locally: UWP builds only in CI.
using System;
using System.Linq;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.Core.Playback;
using Windows.Media.Playback;

namespace Tachyon.XboxNative.Player.Engine
{
    public sealed partial class PlaybackEngine
    {
        const string QualityKey = "playerQuality";
        string _qualityOverride;      // a pick in the menu or the level the server advised (this play)
        string _qualityWhy;           // set while following the server's advice to step down
        string _raiseOffer;           // the server says playback has been smooth: offer the way back
        readonly StallMeter _stalls = new StallMeter();
        long _lastSeekAt = -100_000;
        long _lastQualityReportAt;
        long _bufferingSince;
        bool _qualityReporting;

        /// <summary>The quality of the session that plays (null: older server, or a file sent as it is).</summary>
        public PlayQuality Quality { get { return _session == null ? null : _session.Quality; } }

        /// <summary>The line to show over the picture while the server has lowered the quality; null otherwise.</summary>
        public string QualityLine { get { return PlayerQuality.Line(Quality, _raiseOffer); } }

        /// <summary>The quality line (or the offer to go back) changed.</summary>
        public event Action QualityChanged;

        /// <summary>The device's remembered pick (null: Auto).</summary>
        static string SavedQuality()
        {
            try
            {
                var v = Windows.Storage.ApplicationData.Current.LocalSettings.Values[QualityKey] as string;
                var p = PlayerQuality.Parse(v);
                return p == "auto" ? null : p;
            }
            catch (Exception) { return null; }
        }

        static void SaveQuality(string id)
        {
            try
            {
                var values = Windows.Storage.ApplicationData.Current.LocalSettings.Values;
                if (id == "auto") values.Remove(QualityKey); else values[QualityKey] = id;
            }
            catch (Exception) { /* not remembered: it lasts until the app closes */ }
        }

        /// <summary>What a play asks for now: the pick of this play, else the remembered one, else Auto.</summary>
        string AskedQuality() { return _qualityOverride ?? SavedQuality() ?? "auto"; }

        /// <summary>A new session: count stalls from zero.</summary>
        void QualityOnOpened()
        {
            _stalls.Reset();
            _raiseOffer = null;
            _lastQualityReportAt = _clock.ElapsedMilliseconds;
            _bufferingSince = 0;
        }

        /// <summary>The playback state changed (called with the new one): a freeze that lasts is a stall; a seek's wait or a pause is not.</summary>
        void QualityOnState(MediaPlaybackState s)
        {
            var now = _clock.ElapsedMilliseconds;
            if (s == MediaPlaybackState.Buffering)
            {
                if (_statsPlayed && PositionMs > 0 && now - _lastSeekAt > 3000) { _stalls.Begin(now); if (_bufferingSince == 0) _bufferingSince = now; }
                else _stalls.Cancel();
            }
            else if (s == MediaPlaybackState.Playing)
            {
                _bufferingSince = 0;
                if (_stalls.End(now)) { var _ = ReportQualityAsync(); }
            }
            else { _bufferingSince = 0; _stalls.Cancel(); }
        }

        void QualityOnSeek() { _lastSeekAt = _clock.ElapsedMilliseconds; _stalls.Cancel(); }

        /// <summary>Called by the clock: every 15 s while playing, and when a freeze reaches 10 s.</summary>
        void QualityOnTick()
        {
            if (_session == null || !Remote(_session) || _externalKind != null || _offlinePath != null) return;
            var now = _clock.ElapsedMilliseconds;
            var stuck = State == PlayerState.Buffering && _bufferingSince > 0 && now - _bufferingSince >= 10_000;
            var due = State == PlayerState.Playing && now - _lastQualityReportAt >= 15_000;
            if (stuck || due) { var _ = ReportQualityAsync(); }
        }

        /// <summary>Tells the server how the stream is going (stalls, the player's own line estimate, the buffer) and follows its advice.</summary>
        async Task ReportQualityAsync()
        {
            var s = _session;
            if (_qualityReporting || s == null || !PlayerQuality.Advisable(s.Quality)) return;
            _qualityReporting = true;
            try
            {
                var now = _clock.ElapsedMilliseconds;
                _lastQualityReportAt = now;
                int stalls; long ms;
                _stalls.Totals(now, out stalls, out ms);
                long? kbps = null, ahead = null;
                try
                {
                    var bps = _statsMeter.BitsPerSecond(now);
                    if (bps == null && _statsAdaptive != null) { var inbound = _statsAdaptive.InboundBitsPerSecond; if (inbound > 0) bps = (long)inbound; }
                    if (bps != null && bps > 0) kbps = bps.Value / 1000;
                    var ps = _mp == null ? null : _mp.PlaybackSession;
                    if (ps != null)
                    {
                        var ranges = ps.GetBufferedRanges().Select(r => new System.Collections.Generic.KeyValuePair<long, long>((long)r.Start.TotalMilliseconds, (long)r.End.TotalMilliseconds));
                        ahead = PlayerStats.BufferAheadMs(ranges, (long)ps.Position.TotalMilliseconds);
                    }
                }
                catch (Exception) { /* a number we could not read is left out */ }
                var a = await _api.SessionQualityAsync(s.Id, new QualityReport { Stalls = stalls, BufferingMs = ms, BandwidthKbps = kbps, BufferAheadMs = ahead }).ConfigureAwait(true);
                if (_session == null || _session.Id != s.Id || a == null) return;
                if (a.Action == "lower" && !string.IsNullOrEmpty(a.Level)) await RestartAtQualityAsync(a.Level, a.Cause ?? "connection").ConfigureAwait(true);
                else if (a.Action == "raise") { _raiseOffer = a.Message ?? "Playback has been smooth. You can go back to the original quality."; QualityChanged?.Invoke(); }
                else if (a.Cause == "storage" && !string.IsNullOrEmpty(a.Message)) StorageNote?.Invoke(a.Message);
            }
            catch (Exception) { /* an older server, or a hiccup: the picture is left as it is */ }
            finally { _qualityReporting = false; }
        }

        /// <summary>The server says why a lower quality would not help (slow storage): shown once as a note.</summary>
        public event Action<string> StorageNote;

        async Task RestartAtQualityAsync(string level, string why)
        {
            _qualityOverride = level;
            _qualityWhy = why;
            await ReloadAsync();
        }

        /// <summary>A pick in the Quality menu: remembered on this console, and the stream restarts here.</summary>
        public async Task ChooseQualityAsync(string id)
        {
            if (_session == null) return;
            if (id == PlayerQuality.BackToOriginal) { await RestartAtQualityAsync("original", null); return; }
            id = PlayerQuality.Parse(id);
            if (id == PlayerQuality.Chosen(_session.Quality)) return;
            SaveQuality(id);
            await RestartAtQualityAsync(id, null);
        }
    }
}
