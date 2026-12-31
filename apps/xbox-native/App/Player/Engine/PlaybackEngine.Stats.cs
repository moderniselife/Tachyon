// What the "Stats for nerds" panel reads from the player: the numbers the engine counts while it plays. It only counts; the panel
// asks for a snapshot once a second. UNVERIFIED locally: UWP builds only in CI.
using System;
using System.Collections.Generic;
using System.Linq;
using Tachyon.Core.Playback;
using Windows.Graphics.Display;
using Windows.Media.Playback;
using Windows.Media.Streaming.Adaptive;

namespace Tachyon.XboxNative.Player.Engine
{
    public sealed partial class PlaybackEngine
    {
        readonly ThroughputMeter _statsMeter = new ThroughputMeter();
        readonly StallCounter _statsStalls = new StallCounter();
        AdaptiveMediaSource _statsAdaptive;
        uint _statsLevelBps;
        string _statsError;
        bool _statsPlayed;
        // direct play (no pieces to measure): what arrived since the last look, from how much of the file is downloaded
        double _statsLastProgress;
        long _statsLastAt;
        long? _statsDirectBps;

        long StatsNow() { return _clock.ElapsedMilliseconds; }

        /// <summary>A new stream: count from zero and listen to its downloads.</summary>
        void StatsHookAdaptive(AdaptiveMediaSource source)
        {
            _statsMeter.Reset(); _statsStalls.Reset(); _statsError = null; _statsPlayed = false; _statsLevelBps = 0;
            _statsLastProgress = 0; _statsLastAt = 0; _statsDirectBps = null;
            _statsAdaptive = source;
            if (source == null) return;
            source.DownloadCompleted += (s, a) =>
            {
                try
                {
                    if (a.ResourceType != AdaptiveMediaSourceResourceType.MediaSegment) return;
                    var st = a.Statistics;
                    var last = st.TimeToLastByteReceived;
                    if (last == null) return;
                    var first = st.TimeToFirstByteReceived;
                    var ms = first != null && last.Value > first.Value ? (long)(last.Value - first.Value).TotalMilliseconds : (long)last.Value.TotalMilliseconds;
                    _statsMeter.Add((long)st.ContentBytesReceivedCount, ms, StatsNow());
                }
                catch (Exception) { /* a number we could not read is left out */ }
            };
            source.PlaybackBitrateChanged += (s, a) => { _statsLevelBps = a.NewValue; };
            source.DownloadFailed += (s, a) =>
            {
                // the status only: the address and the tokens on it never go in the panel
                var code = a.HttpResponseMessage == null ? "" : " (HTTP " + (int)a.HttpResponseMessage.StatusCode + ")";
                _statsError = "A piece of the stream did not download" + code;
            };
        }

        /// <summary>A new player: stalls are the times it ran dry after it had started.</summary>
        void StatsHookPlayer(MediaPlayer mp)
        {
            mp.PlaybackSession.PlaybackStateChanged += (s, a) =>
            {
                var st = s.PlaybackState;
                if (st == MediaPlaybackState.Playing) { _statsPlayed = true; _statsStalls.End(StatsNow()); }
                else if (st == MediaPlaybackState.Buffering) { if (_statsPlayed) _statsStalls.Begin(StatsNow()); }
                else if (st == MediaPlaybackState.Paused) _statsStalls.End(StatsNow());
            };
            mp.MediaFailed += (s, a) => { _statsError = "The player stopped: " + a.Error; };
        }

        /// <summary>The numbers now. Call on the UI thread.</summary>
        public LiveStats StatsLive(string subtitle)
        {
            var live = new LiveStats { PlayerName = "Windows media player (Media Foundation)", Subtitle = subtitle, LastError = _statsError, App = StatsApp() };
            var now = StatsNow();
            var mp = _mp;
            if (mp != null)
            {
                var ps = mp.PlaybackSession;
                try
                {
                    if (ps.NaturalVideoWidth > 0) { live.VideoWidth = (int)ps.NaturalVideoWidth; live.VideoHeight = (int)ps.NaturalVideoHeight; }
                    var ranges = ps.GetBufferedRanges().Select(r => new KeyValuePair<long, long>((long)r.Start.TotalMilliseconds, (long)r.End.TotalMilliseconds));
                    live.BufferAheadMs = PlayerStats.BufferAheadMs(ranges, (long)ps.Position.TotalMilliseconds);
                    if (_statsAdaptive == null) StatsDirect(ps, now);
                }
                catch (Exception) { /* the player was closing */ }
            }
            live.Stalls = _statsStalls.Count;
            live.StalledMs = _statsStalls.TotalAt(now);
            live.ThroughputBps = _statsMeter.BitsPerSecond(now);
            if (_statsAdaptive != null)
            {
                if (_statsLevelBps > 0) live.LevelBps = _statsLevelBps;
                try { var inbound = _statsAdaptive.InboundBitsPerSecond; if (inbound > 0) live.EstimateBps = (long)inbound; } catch (Exception) { }
            }
            else live.ThroughputBps = live.ThroughputBps ?? _statsDirectBps;
            try
            {
                var info = DisplayInformation.GetForCurrentView();
                live.Screen = (int)info.ScreenWidthInRawPixels + "×" + (int)info.ScreenHeightInRawPixels;
            }
            catch (Exception) { }
            try
            {
                // the signal sent to the TV (an Xbox draws the app at 1080p and the console scales it to this)
                var hdmi = Windows.Graphics.Display.Core.HdmiDisplayInformation.GetForCurrentView();
                var mode = hdmi == null ? null : hdmi.GetCurrentDisplayMode();
                if (mode != null) live.Output = (int)mode.ResolutionWidthInRawPixels + "×" + (int)mode.ResolutionHeightInRawPixels;
            }
            catch (Exception) { }
            return live;
        }

        // A file played as it is has no pieces: its speed is how much of it arrived since the last look, when the size is known.
        void StatsDirect(MediaPlaybackSession ps, long now)
        {
            var copy = _session == null ? null : _session.Versions.FirstOrDefault(v => v.FileId == _session.FileId);
            var progress = ps.DownloadProgress;
            if (copy != null && copy.Size > 0 && _statsLastAt > 0 && now > _statsLastAt && progress >= _statsLastProgress)
            {
                var bytes = (long)((progress - _statsLastProgress) * copy.Size);
                if (bytes > 0) _statsDirectBps = bytes * 8 * 1000 / (now - _statsLastAt);
                else if (progress >= 0.999) _statsDirectBps = null;
            }
            _statsLastAt = now;
            _statsLastProgress = progress;
        }

        static string StatsApp()
        {
            try
            {
                var v = Windows.ApplicationModel.Package.Current.Id.Version;
                return "Xbox " + v.Major + "." + v.Minor + "." + v.Build;
            }
            catch (Exception) { return "Xbox"; }
        }
    }
}
