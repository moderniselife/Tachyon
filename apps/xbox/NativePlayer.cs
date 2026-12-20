using System;
using Windows.Data.Json;
using Windows.Media.Core;
using Windows.Media.Playback;
using Windows.Media.Streaming.Adaptive;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.Xbox
{
    /// <summary>
    /// Full-screen MediaPlayerElement over the web view. Media Foundation does the decoding, so HEVC,
    /// HDR10 / Dolby Vision (where the console and TV support it) and AC-3 / E-AC-3 / Atmos
    /// passthrough follow the console's own audio and video settings. Progress goes back to the web app,
    /// which reports it to the server through its normal API calls.
    /// </summary>
    sealed class NativePlayer
    {
        readonly MediaPlayerElement _view;
        readonly Action<JsonObject> _post;
        readonly Action _focusWeb;
        readonly DispatcherTimer _tick = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
        MediaPlayer _mp;
        TimeSpan _start;
        bool _live;

        public NativePlayer(MediaPlayerElement view, Action<JsonObject> post, Action focusWeb)
        {
            _view = view;
            _post = post;
            _focusWeb = focusWeb;
            _tick.Tick += (s, e) => SendProgress();
        }

        public bool IsOpen => _view.Visibility == Visibility.Visible;

        public async void Play(JsonObject req)
        {
            Stop(false);
            try
            {
                var uri = new Uri(req.GetNamedString("url"));
                _live = req.GetNamedBoolean("live", false);
                _start = TimeSpan.FromMilliseconds(req.GetNamedNumber("startMs", 0));

                // If the console ends the app now there is no error to catch: leave a note for the next start (RunMarker). No query: it carries the token.
                RunMarker.Note(RunMarker.PlayingPrefix + " hls=" + req.GetNamedBoolean("hls", false) + " live=" + _live + " from=" + (long)_start.TotalSeconds + "s " + uri.GetLeftPart(UriPartial.Path).Split('/')[uri.GetLeftPart(UriPartial.Path).Split('/').Length - 1] + " at=" + DateTime.UtcNow.ToString("yyyy-MM-ddTHH:mm:ssZ"));
                MediaSource source;
                if (req.GetNamedBoolean("hls", false))
                {
                    var r = await AdaptiveMediaSource.CreateFromUriAsync(uri);
                    if (r.Status != AdaptiveMediaSourceCreationStatus.Success)
                    {
                        Fail("The stream could not be opened (" + r.Status + ").");
                        return;
                    }
                    source = MediaSource.CreateFromAdaptiveMediaSource(r.MediaSource);
                }
                else
                {
                    source = MediaSource.CreateFromUri(uri);
                }

                string defaultLang = null;
                if (req.ContainsKey("subtitles"))
                {
                    foreach (var v in req.GetNamedArray("subtitles"))
                    {
                        var s = v.GetObject();
                        var t = Windows.Media.Core.TimedTextSource.CreateFromUri(new Uri(s.GetNamedString("url")));
                        t.Resolved += (ts, a) =>
                        {
                            if (a.Error == null && a.Tracks.Count > 0) a.Tracks[0].Label = s.GetNamedString("label", "Subtitles");
                        };
                        source.ExternalTimedTextSources.Add(t);
                        if (s.GetNamedBoolean("default", false)) defaultLang = s.GetNamedString("label", "");
                    }
                }

                var item = new MediaPlaybackItem(source);
                var meta = item.GetDisplayProperties();
                meta.Type = Windows.Media.MediaPlaybackType.Video;
                meta.VideoProperties.Title = req.GetNamedString("title", "");
                meta.VideoProperties.Subtitle = req.GetNamedString("subtitle", "");
                item.ApplyDisplayProperties(meta);
                item.TimedMetadataTracksChanged += (it, a) =>
                {
                    if (defaultLang == null) return;
                    for (int i = 0; i < it.TimedMetadataTracks.Count; i++)
                        if (it.TimedMetadataTracks[i].Label == defaultLang)
                            it.TimedMetadataTracks.SetPresentationMode((uint)i, TimedMetadataTrackPresentationMode.PlatformPresented);
                };

                _mp = new MediaPlayer { AutoPlay = true, Source = item };
                _mp.MediaOpened += async (s, a) => await _view.Dispatcher.RunAsync(Windows.UI.Core.CoreDispatcherPriority.Normal, () =>
                {
                    if (!_live && _start > TimeSpan.Zero) s.PlaybackSession.Position = _start;
                });
                _mp.MediaEnded += async (s, a) => await _view.Dispatcher.RunAsync(Windows.UI.Core.CoreDispatcherPriority.Normal, () =>
                {
                    _post(new JsonObject { ["type"] = JsonValue.CreateStringValue("ended") });
                    Stop(true);
                });
                _mp.MediaFailed += async (s, a) => await _view.Dispatcher.RunAsync(Windows.UI.Core.CoreDispatcherPriority.Normal, () =>
                    Fail("Playback failed: " + a.ErrorMessage));
                _mp.PlaybackSession.PlaybackStateChanged += async (s, a) => await _view.Dispatcher.RunAsync(Windows.UI.Core.CoreDispatcherPriority.Normal, () =>
                {
                    var state = s.PlaybackState == MediaPlaybackState.Playing ? "playing"
                        : s.PlaybackState == MediaPlaybackState.Paused ? "paused" : "buffering";
                    _post(new JsonObject { ["type"] = JsonValue.CreateStringValue("state"), ["state"] = JsonValue.CreateStringValue(state) });
                });

                AppLog.Write("player: playing " + uri.GetLeftPart(UriPartial.Path) + (_live ? " (live)" : ""));  // no query: it carries the token
                _view.SetMediaPlayer(_mp);
                _view.Visibility = Visibility.Visible;
                _view.Focus(FocusState.Programmatic);
                _tick.Start();
            }
            catch (Exception ex)
            {
                Fail("Could not start playback: " + ex.Message);
            }
        }

        public void Pause() => _mp?.Pause();
        public void Resume() => _mp?.Play();
        public void Seek(double ms)
        {
            if (_mp != null) _mp.PlaybackSession.Position = TimeSpan.FromMilliseconds(Math.Max(0, ms));
        }

        void SendProgress()
        {
            if (_mp == null) return;
            var ps = _mp.PlaybackSession;
            _post(new JsonObject
            {
                ["type"] = JsonValue.CreateStringValue("progress"),
                ["positionMs"] = JsonValue.CreateNumberValue(Math.Round(ps.Position.TotalMilliseconds)),
                ["durationMs"] = JsonValue.CreateNumberValue(_live ? 0 : Math.Round(ps.NaturalDuration.TotalMilliseconds)),
                ["paused"] = JsonValue.CreateBooleanValue(ps.PlaybackState == MediaPlaybackState.Paused),
            });
        }

        void Fail(string message)
        {
            AppLog.Write("player: " + message);
            _post(new JsonObject { ["type"] = JsonValue.CreateStringValue("error"), ["message"] = JsonValue.CreateStringValue(message) });
            Stop(true);
        }

        /// <summary>Tear the player down. When the user closed it (B, end, error) the web page is told, so it leaves the player page.</summary>
        public void Stop(bool notify)
        {
            _tick.Stop();
            var mp = _mp;
            if (mp == null) return;
            RunMarker.Note("running");
            var pos = mp.PlaybackSession.Position.TotalMilliseconds;
            _mp = null;
            _view.SetMediaPlayer(null);
            _view.Visibility = Visibility.Collapsed;
            mp.Pause();
            mp.Source = null;
            mp.Dispose();
            if (notify)
            {
                _post(new JsonObject { ["type"] = JsonValue.CreateStringValue("closed"), ["positionMs"] = JsonValue.CreateNumberValue(Math.Round(pos)) });
                _focusWeb();
            }
        }
    }
}
