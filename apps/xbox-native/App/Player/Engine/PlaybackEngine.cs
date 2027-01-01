// The playback engine: one MediaPlayer, a play session on the server, and everything the player screen
// needs to draw (state, position, skip button, subtitle text) without any UI of its own.
// UNVERIFIED locally: UWP builds only in CI, and it needs a console or PC to run.
// Written for C# 7.3 (the UWP default). Ideas from apps/xbox/NativePlayer.cs; logic from
// apps/android .../ui/PlayerScreen.kt (PlayerViewModel and the menus).
//
// Threading: create it on the UI thread. Every event and property change happens on the UI thread.
// See README.md in this folder for how screens use it.
using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.Core.Diagnostics;
using Tachyon.Core.Playback;
using Tachyon.XboxNative.Services;
using Tachyon.Core.PlayerUi;
using Windows.Media.Core;
using Windows.Media.Playback;
using Windows.Media.Streaming.Adaptive;
using Windows.UI.Core;
using Windows.UI.Xaml;

namespace Tachyon.XboxNative.Player.Engine
{
    public enum PlayerState { Idle, Opening, Buffering, Playing, Paused, Ended, Failed }

    /// <summary>What the user asked of the player (not what the party did to it): watch parties send these on.</summary>
    public enum UserCommandKind { Play, Pause, Seek, OpenedTitle }

    public sealed class UserCommand
    {
        public UserCommandKind Kind { get; set; }
        public long PositionMs { get; set; }
        public string TitleId { get; set; }
    }

    /// <summary>One entry of the Audio or Subtitles menu.</summary>
    public sealed class TrackChoice
    {
        /// <summary>The server's track index; -1 for "Off".</summary>
        public int Index { get; set; }
        public string Label { get; set; }
        public bool Selected { get; set; }
        /// <summary>Subtitles only: a picture track (PGS...) the server burns into the video, so choosing it restarts the stream.</summary>
        public bool BurnedIn { get; set; }
        public SubtitleTrack Text { get; set; }
    }

    public sealed class OpenOptions
    {
        /// <summary>Start here (ms). Null: resume where the server says (ignoring a few seconds at the start or end).</summary>
        public long? StartMs { get; set; }
        public string FileId { get; set; }
        public int? AudioIndex { get; set; }
        public int? SubtitleIndex { get; set; }
        /// <summary>Show the server's default subtitle track (the profile's language preference) when there is one. Default true.</summary>
        public bool AutoSubtitles { get; set; } = true;
    }

    public sealed partial class PlaybackEngine : IDisposable
    {
        public static readonly double[] Speeds = { 0.5, 0.75, 1.0, 1.25, 1.5, 2.0 };

        readonly ApiClient _api;
        readonly CoreDispatcher _ui;
        readonly DispatcherTimer _tick = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(250) };
        DeviceProfile _profile;
        MediaPlayer _mp;
        MediaPlaybackItem _item;
        PlaySession _session;
        readonly NextUp _nextUp = new NextUp();   // survives the session being dropped at the end of an item
        string _titleId;
        // which versions of this title would not open, so neither "Try again" nor the automatic switch comes back to one
        readonly StreamRecovery _recovery = new StreamRecovery();
        IList<MediaVersion> _lastVersions;
        string _lastFileId;
        string _queueId;
        int _openGeneration;                 // bumps on every open so a slow, old open cannot replace a newer one
        List<Cue> _cues = new List<Cue>();
        SubtitleTrack _activeSubtitle;
        int? _burnedSubtitleIndex;
        int? _audioIndex;
        long _lastProgressAt;
        long _startAtOpen;
        string _lastCueText = "";
        SkipAction _lastSkip = SkipAction.None;
        bool _disposed;
        string _offlinePath;                 // set while a download from this device plays (no server session then)
        readonly Dictionary<int, string> _localSubs = new Dictionary<int, string>();

        // A YouTube video or an audiobook (not titles from the library): they have no play session of their own as titles do, so the session
        // the screen sees is made up from them, and the engine reports their progress and gives their stream back itself.
        readonly System.Diagnostics.Stopwatch _clock = System.Diagnostics.Stopwatch.StartNew();
        string _externalKind;                // PlayerSources.KindYouTube / KindAudiobook, else null
        string _probeUrl;                    // the stream's playlist: asked once after a failure, to tell "stopped by an admin" from a broken stream
        string _ytSessionId;                 // the server's stream for a YouTube video: stopped when it is closed
        YouTubeVideo _yt;
        bool _ytLive;
        BookDetail _book;
        List<BookPart> _parts;
        MediaPlaybackList _bookList;
        long _pendingOffsetMs = -1;          // where to go inside a part once it has opened
        long _lastExternalReportMs;
        bool _externalEnded;

        public PlaybackEngine(ApiClient api)
        {
            _api = api;
            var window = CoreWindow.GetForCurrentThread();
            _ui = window != null ? window.Dispatcher : null;
            _tick.Tick += (s, e) => OnTick();
        }

        // ---------- what the screen binds to ----------

        /// <summary>Give this to MediaPlayerElement.SetMediaPlayer. A new one is made for each title, so listen to PlayerChanged.</summary>
        public MediaPlayer MediaPlayer { get { return _mp; } }
        public event Action PlayerChanged;

        public PlayerState State { get; private set; } = PlayerState.Idle;
        public event Action<PlayerState> StateChanged;

        public PlaySession Session { get { return _session; } }
        /// <summary>Raised when a new session opened (title, tracks, chapters, markers and trickplay are all on it).</summary>
        public event Action<PlaySession> SessionOpened;

        /// <summary>A plain-language reason when State is Failed.</summary>
        public string FailureMessage { get; private set; }
        /// <summary>The server's error code when State is Failed for a reason it named (stream_stopped, channel_unavailable, title_missing), else null.</summary>
        public string FailureCode { get; private set; }

        public long PositionMs
        {
            get
            {
                if (_mp == null) return 0;
                var p = (long)_mp.PlaybackSession.Position.TotalMilliseconds;
                // an audiobook is several files: the place is where the listener is in the whole book
                if (_bookList != null && _parts != null) return BookLogic.Global(_parts, (int)_bookList.CurrentItemIndex, p);
                return p;
            }
        }
        public long DurationMs
        {
            get
            {
                if (_bookList != null && _session != null && _session.DurationMs.HasValue) return _session.DurationMs.Value;
                if (_mp != null)
                {
                    var d = _mp.PlaybackSession.NaturalDuration.TotalMilliseconds;
                    if (d > 0 && d < 1e12) return (long)d;
                }
                return _session != null && _session.DurationMs.HasValue ? _session.DurationMs.Value : 0;
            }
        }
        /// <summary>A YouTube video is playing (or was asked for).</summary>
        public bool IsYouTube { get { return _externalKind == PlayerSources.KindYouTube; } }
        /// <summary>An audiobook is playing (or was asked for).</summary>
        public bool IsAudiobook { get { return _externalKind == PlayerSources.KindAudiobook; } }
        /// <summary>A live YouTube stream: nothing to seek.</summary>
        public bool LiveStream { get { return _ytLive; } }
        /// <summary>The YouTube video that plays (its channel, for the Channel chip); null for anything else.</summary>
        public YouTubeVideo YouTube { get { return _yt; } }
        public bool IsPaused { get { return State == PlayerState.Paused; } }
        public bool IsBuffering { get { return State == PlayerState.Buffering || State == PlayerState.Opening; } }

        /// <summary>About 4 times a second while open: position for the scrubber and clock.</summary>
        public event Action<long, long> PositionChanged;

        /// <summary>The skip button that belongs now (None hides it). Raised only when it changes.</summary>
        public SkipAction CurrentSkip { get { return _lastSkip; } }
        public event Action<SkipAction> SkipChanged;

        /// <summary>The subtitle text to draw now ("" for none; lines joined with \n). Raised only when it changes. The app draws it, the system does not.</summary>
        public string SubtitleText { get { return _lastCueText; } }
        public event Action<string> SubtitleTextChanged;

        /// <summary>The user played, paused, sought or opened a title (for watch parties).</summary>
        public event Action<UserCommand> UserCommanded;

        /// <summary>The item is over. The screen usually calls NextAsync (or shows the countdown card first).</summary>
        public event Action Ended;

        /// <summary>The next entry (queue, else the episode the server suggested) is known.</summary>
        public bool HasNext { get { return _nextUp.Has(_queueId); } }

        /// <summary>The server's suggested next episode (still known after the item ended); null with a queue or when there is none.</summary>
        public PlayItem NextItem { get { return _nextUp.Item; } }

        /// <summary>Whether a "next" card should show (credits started or the last 20 s).</summary>
        public bool ShouldPromptNext { get { return _session != null && MarkerLogic.PromptNext(_session.Markers, PositionMs, DurationMs, HasNext); } }

        public double Speed { get; private set; } = 1.0;

        /// <summary>Subtitle offset in ms; positive shows subtitles later. Moves cues in the app, no reload.</summary>
        public int SubtitleOffsetMs { get; private set; }
        public string SubtitleTimingLabel { get { return SubtitleTiming.Label(SubtitleOffsetMs); } }

        // ---------- opening ----------

        /// <summary>Opens a movie or episode. Replaces whatever plays (its session is stopped and saved first). Never throws: failures become State Failed.</summary>
        public Task OpenAsync(string titleId, OpenOptions options = null) { return OpenCoreAsync(titleId, null, options); }

        /// <summary>Tunes in to a live channel (POST /livetv/channels/{id}/play). Same rules as OpenAsync; leaving gives the tuner back.</summary>
        public Task OpenChannelAsync(string channelId) { return OpenCoreAsync(null, channelId, new OpenOptions { AutoSubtitles = false }); }

        async Task OpenCoreAsync(string titleId, string channelId, OpenOptions options)
        {
            options = options ?? new OpenOptions();
            if (channelId != null) titleId = channelId;
            var gen = ++_openGeneration;
            _dubSkip = channelId != null;
            _dubCarry = _dubCarryNext;
            _dubCarryNext = false;
            await CloseCurrentAsync(false);
            if (_titleId != titleId) { SubtitleOffsetMs = 0; _recovery.Reset(); _qualityOverride = null; _qualityWhy = null; }   // a new title starts in sync; a reload (audio, version...) keeps the nudge
            _titleId = titleId;
            SetState(PlayerState.Opening);
            FailureMessage = null;
            FailureCode = null;
            try
            {
                if (_profile == null) { RunMarker.Step("asking the device what it plays"); _profile = await DeviceProfileProvider.GetAsync(); }
                var profile = PlaySafety.Profile(DeviceProfileBuilder.WithSurround(_profile, await SurroundProbe.KeepAsync()), PlaySafe.Step);   // surround when "Keep surround sound" is On, or Automatic and the output takes it; else stereo
                RunMarker.Step("asking the server to play (up to " + profile.MaxHeight + "p, HDR " + (profile.Hdr ? "yes" : "no") + ", " + string.Join(" ", profile.VideoCodecs) + ")");
                var session = channelId != null
                    ? await _api.LivePlayAsync(channelId, profile)
                    : await _api.PlayAsync(titleId, profile, options.AudioIndex, options.SubtitleIndex, options.StartMs, options.FileId, AskedQuality(), _qualityWhy);
                if (gen != _openGeneration) { Quietly(_api.PlaybackStopAsync(session.Id, 0)); return; }
                _burnedSubtitleIndex = options.SubtitleIndex;
                _audioIndex = options.AudioIndex;
                await StartSessionAsync(session, options, gen);
            }
            catch (PlaybackApiException e) { if (gen == _openGeneration) Fail(PlaybackErrors.Message(e), e.Code); }
            catch (OperationCanceledException) { if (gen == _openGeneration) Fail("The server took too long to start this. Try again."); }
            catch (Exception e) { if (gen == _openGeneration) Fail("Could not start playback: " + e.Message); }
        }

        async Task StartSessionAsync(PlaySession session, OpenOptions options, int gen)
        {
            _lastVersions = session.Versions; _lastFileId = session.FileId;
            var plan = PlaybackPlanner.Plan(session, _api.BaseUrl, _api.PlaybackToken);
            _probeUrl = plan.Ok && plan.IsHls ? plan.Url : null;
            if (!plan.Ok) { _session = session; Fail(plan.Unsupported); Quietly(_api.PlaybackStopAsync(session.Id, 0)); return; }

            // If the console ends the app now there is no error to catch: leave a note for the next start (RunMarker).
            RunMarker.Step(PlayBreadcrumb.Describe(session, plan.IsHls, options.StartMs ?? session.StartMs, DateTime.UtcNow));
            // the TV goes to 4K and HDR before the first frame (and back to normal for a title that has neither)
            var copy = session.Versions.FirstOrDefault(v => v.FileId == session.FileId);
            await TvMode.ForAsync(TvModeLogic.Want(session.Method, copy == null ? null : copy.Hdr, copy == null ? null : copy.Resolution));
            if (gen != _openGeneration) { Quietly(_api.PlaybackStopAsync(session.Id, 0)); return; }
            MediaSource source;
            // a stream with a dub where Windows did not list the audio renditions is opened again with the server's fallback playlist
            var uri = new Uri(plan.IsHls && _separateOriginal && session.DubTracks.Any() ? DubLogic.SeparateOriginalUrl(plan.Url) : plan.Url);
            if (plan.IsHls)
            {
                RunMarker.Step("opening the HLS stream");
                var r = await AdaptiveMediaSource.CreateFromUriAsync(uri);
                RunMarker.Step("HLS stream: " + r.Status);
                if (gen != _openGeneration) { Quietly(_api.PlaybackStopAsync(session.Id, 0)); return; }
                if (r.Status != AdaptiveMediaSourceCreationStatus.Success)
                {
                    _session = session;
                    var stopped = await StoppedByServerAsync(session);
                    if (gen != _openGeneration) return;
                    if (stopped != null) { Fail(PlaybackErrors.Message(stopped), stopped.Code); return; }
                    if (await FallBackAsync(session)) return;
                    Fail("The stream could not be opened (" + r.Status + ").");
                    Quietly(_api.PlaybackStopAsync(session.Id, 0));
                    return;
                }
                StatsHookAdaptive(r.MediaSource);
                source = MediaSource.CreateFromAdaptiveMediaSource(r.MediaSource);
            }
            else
            {
                StatsHookAdaptive(null);
                source = MediaSource.CreateFromUri(uri);
            }

            await BeginAsync(session, source, options, gen);
        }

        /// <summary>Everything after the media source exists: the player, the events, the default subtitles. Shared by streams and downloads.</summary>
        async Task BeginAsync(PlaySession session, MediaSource source, OpenOptions options, int gen, MediaPlaybackList list = null)
        {
            _session = session;
            HasPlayed = false;
            QualityOnOpened();
            _nextUp.Capture(session);
            _startAtOpen = options.StartMs.HasValue ? options.StartMs.Value : PlaybackLogic.ResumeAt(session.StartMs, session.DurationMs);
            _lastExternalReportMs = _clock.ElapsedMilliseconds;
            _externalEnded = false;
            if (list == null)
            {
                _item = new MediaPlaybackItem(source);
                var meta = _item.GetDisplayProperties();
                meta.Type = Windows.Media.MediaPlaybackType.Video;
                meta.VideoProperties.Title = session.Title.Title ?? "";
                meta.VideoProperties.Subtitle = session.Title.ShowTitle ?? (_externalKind != null ? session.Title.Code : null) ?? "";
                _item.ApplyDisplayProperties(meta);
                // The app draws subtitles itself (so they can be moved in time and styled); keep the system from drawing any.
                // The tracks can be there before the event is listened to (Microsoft's own sample looks both ways), so look now too, and
                // again when the media opens.
                _item.TimedMetadataTracksChanged += (it, a) => DisableSystemSubtitles(it);
                DisableSystemSubtitles(_item);
            }
            else _item = null;

            DubSessionBegan(session, gen);
            RunMarker.Step("creating the media player");
            var mp = new MediaPlayer { AutoPlay = true };
            if (PlaySafe.Step >= PlaySafety.PlainScreen) mp.CommandManager.IsEnabled = false;
            _playedMs = 0;
            RunMarker.Step("giving it the video");
            mp.Source = list != null ? (IMediaPlaybackSource)list : _item;
            mp.PlaybackSession.PlaybackRate = Speed;
            mp.Volume = LoudnessLogic.Volume(session.Loudness, AppSession.Store.Current.EvenOutVolume);   // the "Even out volume" setting, on unless switched off
            mp.MediaOpened += (s, a) => { RunMarker.Step("the media opened"); OnUi(() => { if (ReferenceEquals(mp, _mp)) OnOpened(mp); }); };
            mp.MediaEnded += (s, a) => OnUi(() => { if (ReferenceEquals(mp, _mp)) OnEnded(); });
            mp.MediaFailed += (s, a) =>
            {
                var why = a.Error + " 0x" + (a.ExtendedErrorCode == null ? 0 : a.ExtendedErrorCode.HResult).ToString("X8");
                var said = a.ErrorMessage;
                RunMarker.Step("the media failed: " + why + " " + said);
                var sess = _session;
                OnUi(async () =>
                {
                    if (!ReferenceEquals(mp, _mp)) return;
                    var stopped = await StoppedByServerAsync(sess);
                    if (!ReferenceEquals(mp, _mp)) return;
                    if (stopped != null) Fail(PlaybackErrors.Message(stopped), stopped.Code);
                    else if (await FallBackAsync(sess)) { }
                    else Fail("This video could not be played on this device." + (string.IsNullOrEmpty(said) ? " (" + why + ")" : " (" + said + ")"));
                });
            };
            mp.PlaybackSession.PlaybackStateChanged += (s, a) => OnUi(() => { if (ReferenceEquals(mp, _mp)) OnPlaybackState(mp.PlaybackSession.PlaybackState); });
            StatsHookPlayer(mp);
            _mp = mp;
            RunMarker.Step("attaching the player to the screen");
            PlayerChanged?.Invoke();
            RunMarker.Step("attached");

            _cues = new List<Cue>();
            _activeSubtitle = null;
            SetSubtitleText("");
            _lastProgressAt = 0;
            _tick.Start();
            SessionOpened?.Invoke(session);
            UserCommanded?.Invoke(new UserCommand { Kind = UserCommandKind.OpenedTitle, TitleId = _titleId, PositionMs = _startAtOpen });

            // The server's default subtitle track (the profile's language) when nothing was chosen and no picture subtitle is burned in.
            if (options.AutoSubtitles && !options.SubtitleIndex.HasValue)
            {
                var def = session.Subtitles.FirstOrDefault(t => t.IsDefault);
                if (def != null) await LoadSubtitleAsync(def, gen);
            }
        }

        /// <summary>
        /// Plays a YouTube video or a title's trailer (POST /youtube/videos/{id}/play). It reports its place every 15 s and on pause,
        /// and gives the stream back when closed. Never throws: failures become State Failed. startS: carry on from here (a restart).
        /// </summary>
        public async Task OpenYouTubeAsync(string videoId, double? startS = null)
        {
            var gen = ++_openGeneration;
            await CloseCurrentAsync(false);
            _queueId = null;
            SubtitleOffsetMs = 0;
            _titleId = videoId;
            _audioIndex = null;
            _burnedSubtitleIndex = null;
            SetState(PlayerState.Opening);
            FailureMessage = null;
            FailureCode = null;
            try
            {
                var p = await _api.YouTubePlayAsync(videoId, false, startS);
                if (gen != _openGeneration) { Quietly(_api.YouTubeStopAsync(p.Id)); return; }
                _ytSessionId = p.Id;
                _yt = p.Video;
                _ytLive = p.Live;
                _externalKind = PlayerSources.KindYouTube;
                // the session id in the address is its credential; Urls.Media adds the token only for the person's own server
                var uri = new Uri(Urls.Media(_api.BaseUrl, p.HlsUrl, _api.PlaybackToken) ?? p.HlsUrl);
                _probeUrl = uri.ToString();
                var made = await AdaptiveMediaSource.CreateFromUriAsync(uri);
                if (gen != _openGeneration) return;   // the newer open (or the stop) gives this session back
                if (made.Status != AdaptiveMediaSourceCreationStatus.Success)
                {
                    var stopped = await StoppedByServerAsync(null);
                    if (gen != _openGeneration) return;
                    if (stopped != null) Fail(PlaybackErrors.Message(stopped), stopped.Code); else Fail("The video could not be opened (" + made.Status + ").");
                    return;
                }
                var session = new PlaySession { Id = "", Title = PlayerSources.YouTubeItem(p), Method = "hls", DurationMs = p.DurationMs, Ready = true };
                StatsHookAdaptive(made.MediaSource);
                await BeginAsync(session, MediaSource.CreateFromAdaptiveMediaSource(made.MediaSource), new OpenOptions { StartMs = 0, AutoSubtitles = false }, gen);
            }
            catch (OperationCanceledException) { if (gen == _openGeneration) Fail("The server took too long to start this. Try again."); }
            catch (PlaybackApiException e) { if (gen == _openGeneration) Fail(PlaybackErrors.Message(e), e.Code); }
            catch (Exception e) { if (gen == _openGeneration) Fail(e is ApiException ? e.Message : Friendly.Message(e)); }
        }

        /// <summary>
        /// Plays an audiobook: its parts one after the other (the position and length are those of the whole book), from startMs.
        /// It saves its place every 15 s, on pause and when closed. Never throws: failures become State Failed.
        /// </summary>
        public async Task OpenAudiobookAsync(BookDetail book, long startMs)
        {
            var gen = ++_openGeneration;
            await CloseCurrentAsync(false);
            _queueId = null;
            SubtitleOffsetMs = 0;
            _titleId = book.Id;
            _audioIndex = null;
            _burnedSubtitleIndex = null;
            SetState(PlayerState.Opening);
            FailureMessage = null;
            FailureCode = null;
            try
            {
                var parts = BookLogic.Parts(book);
                if (parts.Count == 0) { Fail("This audiobook has no audio to play yet."); return; }
                var list = new MediaPlaybackList { AutoRepeatEnabled = false };
                foreach (var part in parts)
                {
                    // a part is on the person's own server: Urls.Media adds the token only there
                    var address = Urls.Media(_api.BaseUrl, part.Url, _api.PlaybackToken);
                    Uri uri;
                    if (address == null || !Uri.TryCreate(address, UriKind.Absolute, out uri)) { Fail("This audiobook could not be opened."); return; }
                    list.Items.Add(new MediaPlaybackItem(MediaSource.CreateFromUri(uri)));
                }
                int index; long offset;
                BookLogic.Locate(parts, startMs, out index, out offset);
                list.StartingItem = list.Items[index];
                list.CurrentItemChanged += (s, a) => OnUi(() => { if (ReferenceEquals(s, _bookList)) ApplyPendingOffset(); });
                var total = PlayerSources.BookTotal(book, parts);
                _book = book;
                _parts = parts;
                _bookList = list;
                _pendingOffsetMs = offset;
                _externalKind = PlayerSources.KindAudiobook;
                var session = new PlaySession
                {
                    Id = "", Title = PlayerSources.BookItem(book, total), Method = "direct", DurationMs = total, Ready = true,
                    Chapters = PlayerSources.BookChapters(book, total),
                };
                StatsHookAdaptive(null);
                await BeginAsync(session, null, new OpenOptions { StartMs = 0, AutoSubtitles = false }, gen, list);
            }
            catch (Exception e) { if (gen == _openGeneration) Fail("Could not play this audiobook: " + e.Message); }
        }

        void ApplyPendingOffset()
        {
            if (_mp == null || _pendingOffsetMs < 0) return;
            var at = _pendingOffsetMs;
            _pendingOffsetMs = -1;
            if (at > 0) _mp.PlaybackSession.Position = TimeSpan.FromMilliseconds(at);
        }

        /// <summary>Previous (-1) or next (+1) chapter of an audiobook; with no chapters its audio files stand in.</summary>
        public void StepChapter(int direction)
        {
            if (_book == null || _parts == null) return;
            var to = PlayerSources.ChapterTarget(_parts, _book.Chapters, PositionMs, direction);
            if (to.HasValue) SeekTo(to.Value);
        }

        /// <summary>
        /// Plays a finished download from this device: no play session, no server calls (the app reports what was watched afterwards).
        /// Never throws: failures become State Failed.
        /// </summary>
        public async Task OpenOfflineAsync(OfflineItem item, OfflineStore store, long? startMs = null)
        {
            var gen = ++_openGeneration;
            await CloseCurrentAsync(false);
            _queueId = null;
            if (_titleId != item.TitleId) SubtitleOffsetMs = 0;
            _titleId = item.TitleId;
            SetState(PlayerState.Opening);
            FailureMessage = null;
            FailureCode = null;
            try
            {
                var path = store.FileOf(item);
                if (path == null) { Fail("This download is no longer on the device."); return; }
                var file = await Windows.Storage.StorageFile.GetFileFromPathAsync(path);
                if (gen != _openGeneration) return;
                var session = new PlaySession
                {
                    Id = "",   // no server session: Remote() is false for it
                    Title = new PlayItem
                    {
                        Id = item.TitleId, Kind = item.Kind, Title = item.Title, Code = item.Subtitle,
                        ShowTitle = item.Kind == "episode" ? item.Title : null, DurationMs = item.DurationMs,
                    },
                    Method = "direct", DurationMs = item.DurationMs, Ready = true,
                };
                _localSubs.Clear();
                var n = 0;
                foreach (var s in item.SubtitleFiles)
                {
                    var sp = store.PathOf(s.File);
                    if (!System.IO.File.Exists(sp)) continue;
                    session.Subtitles.Add(new SubtitleTrack { Index = n, Language = s.Language, Title = s.Title });
                    _localSubs[n++] = sp;
                }
                _offlinePath = path;
                _burnedSubtitleIndex = null;
                _audioIndex = null;
                StatsHookAdaptive(null);
                await BeginAsync(session, MediaSource.CreateFromStorageFile(file), new OpenOptions { StartMs = startMs, AutoSubtitles = false }, gen);
            }
            catch (Exception e) { if (gen == _openGeneration) Fail("Could not play this download: " + e.Message); }
        }

        /// <summary>A play session on the server (a download from this device has none).</summary>
        static bool Remote(PlaySession s) { return s != null && !string.IsNullOrEmpty(s.Id); }

        void OnOpened(MediaPlayer mp)
        {
            if (mp != _mp) return;
            if (_bookList != null) { ApplyPendingOffset(); return; }
            if (_item != null) DisableSystemSubtitles(_item);
            if (_startAtOpen > 0) { mp.PlaybackSession.Position = TimeSpan.FromMilliseconds(_startAtOpen); _startAtOpen = 0; }
            SelectAudioOnItem();
            DubItemOpened(_openGeneration);
        }

        void DisableSystemSubtitles(MediaPlaybackItem it)
        {
            try
            {
                for (uint i = 0; i < it.TimedMetadataTracks.Count; i++)
                    it.TimedMetadataTracks.SetPresentationMode(i, TimedMetadataTrackPresentationMode.Disabled);
            }
            catch (Exception) { /* a track that cannot be switched off is left alone */ }
        }

        /// <summary>A picture has played in this session: from then on, waiting is a stall and not a slow start.</summary>
        public bool HasPlayed { get; private set; }

        void OnPlaybackState(MediaPlaybackState s)
        {
            if (_mp == null || State == PlayerState.Failed || State == PlayerState.Ended) return;
            var wasPaused = State == PlayerState.Paused;
            var hadPlayed = HasPlayed;
            if (s == MediaPlaybackState.Playing) HasPlayed = true;
            QualityOnState(s);
            switch (s)
            {
                case MediaPlaybackState.Playing: SetState(PlayerState.Playing); break;
                case MediaPlaybackState.Paused: SetState(PlayerState.Paused); SendProgress(true); _resumeSince = 0; break;
                case MediaPlaybackState.Opening:
                case MediaPlaybackState.Buffering: SetState(PlayerState.Buffering); break;
            }
            // play pressed after a pause: make sure it starts (see ResumeWatch)
            if (wasPaused && s != MediaPlaybackState.Paused && ResumeWatch.Arms(hadPlayed, PositionMs) && Remote(_session) && !_ytLive && _externalKind == null && _offlinePath == null)
            {
                _resumeSince = Environment.TickCount == 0 ? 1 : Environment.TickCount;
                _resumeFrom = PositionMs;
                _resumeNudged = false;
                if (_resumeTitle != _titleId) { _resumeTitle = _titleId; _resumeReopens = 0; }
            }
        }

        // The resume watch: set when play is pressed after a pause, checked by the clock.
        int _resumeSince;
        long _resumeFrom;
        bool _resumeNudged;
        int _resumeReopens;
        string _resumeTitle;

        void CheckResume()
        {
            if (_resumeSince == 0) return;
            if (State == PlayerState.Paused) { _resumeSince = 0; return; }
            var elapsed = (Environment.TickCount - _resumeSince) / 1000.0;
            var moved = State == PlayerState.Playing && Math.Abs(PositionMs - _resumeFrom) > 400;
            if (moved) { _resumeSince = 0; return; }
            switch (ResumeWatch.Next(elapsed, false, _resumeNudged))
            {
                case ResumeAction.Nudge:
                    _resumeNudged = true;
                    _mp.PlaybackSession.Position = TimeSpan.FromMilliseconds(PositionMs);
                    _mp.Play();
                    break;
                case ResumeAction.Reopen:
                    _resumeSince = 0;
                    if (_resumeReopens < 2) { _resumeReopens++; var _ = ReloadAsync(); }
                    break;
            }
        }

        void OnEnded()
        {
            if (_mp == null) return;
            SetState(PlayerState.Ended);
            var s = _session;
            var dur = DurationMs;
            if (Remote(s)) Quietly(_api.PlaybackStopAsync(s.Id, dur));
            if (_externalKind != null) { ReportExternal(true); _externalEnded = true; }
            _session = null;
            Ended?.Invoke();
        }

        /// <summary>
        /// A version that will not open: note it and, once a title, move to the next best other version by itself instead of showing an error.
        /// False when there is nothing left to try (or it already did).
        /// </summary>
        async Task<bool> FallBackAsync(PlaySession failed)
        {
            if (failed == null || _offlinePath != null || _externalKind != null) return false;
            _recovery.RecordFailure(failed.FileId);
            if (!_recovery.CanRetryAutomatically) return false;
            var next = _recovery.Next(failed.Versions, failed.FileId);
            if (next == null) return false;
            _recovery.NoteAutomatic();
            RunMarker.Step("this version would not open: trying another");
            await ReloadAsync(null, next.FileId);
            return true;
        }

        /// <summary>True when the title has another version that has not failed yet (the "Try another version" button).</summary>
        public bool CanTryAnotherVersion
        {
            get { return _offlinePath == null && _externalKind == null && _lastVersions != null && _recovery.Next(_lastVersions, _lastFileId) != null; }
        }

        /// <summary>Plays the next best other version from <paramref name="startMs"/>; the one that just failed is not tried again.</summary>
        public Task TryAnotherVersionAsync(long? startMs)
        {
            _recovery.RecordFailure(_lastFileId);
            var next = _lastVersions == null ? null : _recovery.Next(_lastVersions, _lastFileId);
            if (next == null || _titleId == null) return Task.CompletedTask;
            return OpenCoreAsync(_titleId, null, new OpenOptions { StartMs = startMs, FileId = next.FileId });
        }

        void Fail(string message, string code = null)
        {
            FailureMessage = message;
            FailureCode = code;
            RunMarker.Step("failed: " + message);
            _tick.Stop();
            var s = _session;
            // a session the server ended on purpose has nothing left to stop or save
            if (Remote(s) && !PlaybackErrors.IsStopped(code)) Quietly(_api.PlaybackStopAsync(s.Id, PositionMs));
            TearDownPlayer();
            _session = null;
            _nextUp.Clear();
            SetState(PlayerState.Failed);
        }

        // ---------- transport ----------

        public void Play()
        {
            if (_mp == null) return;
            _mp.Play();
            UserCommanded?.Invoke(new UserCommand { Kind = UserCommandKind.Play, PositionMs = PositionMs });
        }

        public void Pause()
        {
            if (_mp == null) return;
            _mp.Pause();
            UserCommanded?.Invoke(new UserCommand { Kind = UserCommandKind.Pause, PositionMs = PositionMs });
        }

        public void TogglePlayPause() { if (State == PlayerState.Paused) Play(); else Pause(); }

        /// <summary>Jump to a position (clamped). User-driven: raises UserCommanded.</summary>
        public void SeekTo(long positionMs)
        {
            if (_mp == null || _ytLive) return;
            var d = DurationMs;
            var p = Math.Max(0, d > 0 ? Math.Min(positionMs, d) : positionMs);
            if (_bookList != null && _parts != null)
            {
                int index; long offset;
                BookLogic.Locate(_parts, p, out index, out offset);
                if (index == (int)_bookList.CurrentItemIndex) _mp.PlaybackSession.Position = TimeSpan.FromMilliseconds(offset);
                else { _pendingOffsetMs = offset; _bookList.MoveTo((uint)index); }
            }
            else _mp.PlaybackSession.Position = TimeSpan.FromMilliseconds(p);
            QualityOnSeek();
            UserCommanded?.Invoke(new UserCommand { Kind = UserCommandKind.Seek, PositionMs = p });
            UpdateCuesAndSkip();
        }

        /// <summary>Skip back (negative) or forward by deltaMs, e.g. -10000 / +30000.</summary>
        public void SeekBy(long deltaMs) { SeekTo(PlaybackLogic.Seek(PositionMs, deltaMs, DurationMs)); }

        // The same moves for a watch party to make: they do not raise UserCommanded, so nothing echoes back.
        public void ApplyRemotePlaying(bool playing) { if (_mp == null) return; if (playing) _mp.Play(); else _mp.Pause(); }
        public void ApplyRemoteSeek(long positionMs)
        {
            if (_mp == null) return;
            _mp.PlaybackSession.Position = TimeSpan.FromMilliseconds(Math.Max(0, positionMs));
            UpdateCuesAndSkip();
        }

        public void SetSpeed(double rate)
        {
            Speed = rate;
            if (_mp != null) _mp.PlaybackSession.PlaybackRate = rate;
        }

        // ---------- skip, next, queue ----------

        /// <summary>Does what the skip button says: seeks past the intro or credits, or moves to the next episode.</summary>
        public async Task PerformSkipAsync()
        {
            var a = _lastSkip;
            switch (a.Kind)
            {
                case SkipKind.SkipIntro:
                case SkipKind.SkipCredits:
                    if (a.ToMs.HasValue) SeekTo(a.ToMs.Value);
                    break;
                case SkipKind.NextEpisode:
                    await NextAsync();
                    break;
            }
        }

        /// <summary>Plays a queue (playlist, collection, show...). The engine then moves through it with NextAsync / PreviousAsync.</summary>
        public async Task OpenQueueAsync(QueueRequest request, OpenOptions options = null)
        {
            try
            {
                var q = await _api.CreateQueueAsync(request);
                if (q == null || q.Items.Count == 0) { Fail("There is nothing to play in that list."); return; }
                _queueId = q.Id;
                var first = q.Items[Math.Max(0, Math.Min(q.Index, q.Items.Count - 1))];
                await OpenAsync(first.Id, options);
            }
            catch (PlaybackApiException e) { Fail(PlaybackErrors.Message(e), e.Code); }
            catch (Exception e) { Fail("Could not start the list: " + e.Message); }
        }

        /// <summary>Stop using a queue (the next episode comes from the server's suggestion again).</summary>
        public void DetachQueue() { _queueId = null; }

        /// <summary>Plays the next queue entry, else the server's suggested next episode. False when there is none.</summary>
        public async Task<bool> NextAsync()
        {
            try
            {
                if (_queueId != null)
                {
                    var step = await _api.QueueNextAsync(_queueId);
                    if (step == null || step.Item == null) return false;
                    await OpenAsync(step.Item.Id);
                    return true;
                }
                var next = _nextUp.Item;
                if (next == null) return false;
                await OpenAsync(next.Id, new OpenOptions { StartMs = 0 });
                return true;
            }
            catch (Exception) { return false; }
        }

        public async Task<bool> PreviousAsync()
        {
            if (_queueId == null) return false;
            try
            {
                var step = await _api.QueuePreviousAsync(_queueId);
                if (step == null || step.Item == null) return false;
                await OpenAsync(step.Item.Id);
                return true;
            }
            catch (Exception) { return false; }
        }

        // ---------- audio ----------

        /// <summary>The file's audio tracks as menu rows.</summary>
        public List<TrackChoice> AudioChoices()
        {
            var list = new List<TrackChoice>();
            if (_session == null) return list;
            var audio = _session.AudioTracks.ToList();
            var current = _audioIndex ?? (audio.FirstOrDefault(t => t.IsDefault) ?? audio.FirstOrDefault())?.Index;
            for (var n = 0; n < audio.Count; n++)
                list.Add(new TrackChoice { Index = audio[n].Index, Label = TrackLabel(audio[n], "Track " + (n + 1)), Selected = audio[n].Index == current });
            return list;
        }

        /// <summary>Switches audio: on a direct file the player's own track changes (no restart); on a converted stream the server starts a new session at the same place.</summary>
        public async Task SelectAudioAsync(int serverTrackIndex)
        {
            if (_session == null || _titleId == null) return;
            if (_audioIndex == serverTrackIndex) return;
            _audioIndex = serverTrackIndex;
            if (!_session.IsHls && SelectAudioOnItem()) return;
            await ReloadAsync();
        }

        /// <summary>Selects the player's own audio track that matches the chosen server track (by order among the file's audio tracks).</summary>
        bool SelectAudioOnItem()
        {
            if (_item == null || _session == null || _session.IsHls || !_audioIndex.HasValue) return false;
            var audio = _session.AudioTracks.ToList();
            var ordinal = audio.FindIndex(t => t.Index == _audioIndex.Value);
            if (ordinal < 0 || ordinal >= _item.AudioTracks.Count) return false;
            _item.AudioTracks.SelectedIndex = ordinal;
            return true;
        }

        // ---------- subtitles ----------

        /// <summary>Off, the server's text tracks (drawn by the app) and picture tracks (burned in by the server).</summary>
        public List<TrackChoice> SubtitleChoices()
        {
            var list = new List<TrackChoice>();
            if (_session == null) return list;
            var anyOn = _activeSubtitle != null || _burnedSubtitleIndex.HasValue;
            list.Add(new TrackChoice { Index = -1, Label = "Off", Selected = !anyOn });
            foreach (var t in _session.Subtitles)
                list.Add(new TrackChoice { Index = t.Index, Label = SubtitleLabel(t), Text = t, Selected = _activeSubtitle != null && _activeSubtitle.Index == t.Index });
            var textIndexes = new HashSet<int>(_session.Subtitles.Select(t => t.Index));
            foreach (var t in _session.Tracks.Where(x => x.Type == "subtitle" && !textIndexes.Contains(x.Index)))
                list.Add(new TrackChoice { Index = t.Index, Label = TrackLabel(t, "Subtitles") + " (picture)", BurnedIn = true, Selected = _burnedSubtitleIndex == t.Index });
            return list;
        }

        /// <summary>Choose a row from SubtitleChoices (Index -1 turns subtitles off).</summary>
        public async Task SelectSubtitleAsync(TrackChoice choice)
        {
            if (_session == null) return;
            if (choice.BurnedIn)
            {
                _burnedSubtitleIndex = choice.Index;
                _activeSubtitle = null;
                await ReloadAsync();
                return;
            }
            var hadBurned = _burnedSubtitleIndex.HasValue;
            _burnedSubtitleIndex = null;
            if (hadBurned) { _activeSubtitle = choice.Text; await ReloadAsync(choice.Text); return; }
            if (choice.Index < 0 || choice.Text == null)
            {
                _activeSubtitle = null;
                _cues = new List<Cue>();
                SetSubtitleText("");
                return;
            }
            await LoadSubtitleAsync(choice.Text, _openGeneration);
        }

        async Task LoadSubtitleAsync(SubtitleTrack track, int gen)
        {
            try
            {
                string text;
                string local;
                if (_offlinePath != null && _localSubs.TryGetValue(track.Index, out local)) text = System.IO.File.ReadAllText(local);
                else text = await _api.PlaybackGetTextAsync(MediaUrls.Absolute(track.Url, _api.BaseUrl, _api.PlaybackToken));
                if (gen != _openGeneration) return;
                _cues = WebVtt.Parse(text);
                _activeSubtitle = track;
                UpdateCuesAndSkip();
            }
            catch (Exception)
            {
                // A subtitle that does not load must not stop the film.
                if (gen == _openGeneration) { _cues = new List<Cue>(); _activeSubtitle = null; SetSubtitleText(""); }
            }
        }

        /// <summary>Earlier (negative) or Later (positive) by SubtitleTiming.Step; 0 resets. The cues move in the app, instantly.</summary>
        public void NudgeSubtitles(int byMs)
        {
            SubtitleOffsetMs = SubtitleTiming.Nudge(SubtitleOffsetMs, byMs);
            UpdateCuesAndSkip();
        }

        // ---------- versions, chapters, restart ----------

        /// <summary>Plays another copy (file) of the same title from the same place.</summary>
        public async Task SelectVersionAsync(string fileId)
        {
            if (_session == null || fileId == _session.FileId) return;
            await ReloadAsync(null, fileId);
        }

        /// <summary>Seeks to the start of a chapter from Session.Chapters.</summary>
        public void SeekToChapter(Chapter c) { SeekTo(c.StartMs); }

        public int CurrentChapter { get { return _session == null ? -1 : ChapterLogic.At(_session.Chapters, PositionMs); } }

        /// <summary>
        /// A new session for what plays now, from <paramref name="startMs"/>, with the same version, audio and subtitles
        /// (a stall or a restart). False when there is no session to take them from: the caller opens the title itself.
        /// </summary>
        public async Task<bool> TryReopenAsync(long? startMs)
        {
            if (_session == null || _titleId == null || State == PlayerState.Failed || _offlinePath != null || _externalKind != null || !Remote(_session)) return false;
            await ReloadAsync(null, null, startMs);
            return true;
        }

        /// <summary>Starts a new session for the same title at the current place (audio / picture subtitle / version changes).</summary>
        async Task ReloadAsync(SubtitleTrack textSubtitle = null, string fileId = null, long? startMs = null)
        {
            if (_offlinePath != null || _externalKind != null) return;   // a download, a video from YouTube or a book is one stream: nothing to start again
            var titleId = _titleId;
            var pos = startMs ?? PositionMs;
            _dubCarryNext = true;   // the same film again: the dub choice stays
            var opts = new OpenOptions
            {
                StartMs = pos,
                AudioIndex = _audioIndex,
                SubtitleIndex = _burnedSubtitleIndex,
                FileId = fileId ?? (_session == null ? null : _session.FileId),
                AutoSubtitles = false,
            };
            var keepText = textSubtitle ?? (_burnedSubtitleIndex.HasValue ? null : _activeSubtitle);
            await OpenAsync(titleId, opts);
            if (keepText != null && _session != null && State != PlayerState.Failed)
            {
                // The new session has the same text tracks (same index): bring the one in use back.
                var again = _session.Subtitles.FirstOrDefault(t => t.Index == keepText.Index) ?? keepText;
                await LoadSubtitleAsync(again, _openGeneration);
            }
        }

        // ---------- the clock ----------

        const int SteadyMs = 20_000;   // the picture has moved this long: an end after this is not a crash on Play
        int _playedMs;

        void OnTick()
        {
            if (_mp == null) return;
            var pos = PositionMs;
            var dur = DurationMs;
            if (State == PlayerState.Playing && _playedMs < SteadyMs)
            {
                _playedMs += (int)_tick.Interval.TotalMilliseconds;
                if (_playedMs >= SteadyMs) RunMarker.Step(PlayTrail.PlayingWell);
            }
            PositionChanged?.Invoke(pos, dur);
            CheckResume();
            QualityOnTick();
            UpdateCuesAndSkip();
            if (State == PlayerState.Paused && _externalKind == null && Environment.TickCount - _lastProgressAt >= 10_000)
            {
                // a paused player keeps reporting (paused): the server keeps its stream ready instead of dropping it as abandoned
                _lastProgressAt = Environment.TickCount == 0 ? 1 : Environment.TickCount;
                SendProgress(true);
            }
            if (State == PlayerState.Playing)
            {
                if (_externalKind != null)
                {
                    // a video or a book reports every 15 s
                    var due = _externalKind == PlayerSources.KindYouTube
                        ? YouTubePlayback.ReportDue(_clock.ElapsedMilliseconds, _lastExternalReportMs, true, _ytLive)
                        : BookLogic.SaveDue(_clock.ElapsedMilliseconds, _lastExternalReportMs, true);
                    if (due) ReportExternal(false);
                }
                else
                {
                    var now = Environment.TickCount;
                    if (now - _lastProgressAt >= PlaybackLogic.ProgressIntervalMs || _lastProgressAt == 0) { _lastProgressAt = now; SendProgress(false); }
                }
            }
        }

        void UpdateCuesAndSkip()
        {
            if (_mp == null) return;
            var pos = PositionMs;
            if (_cues.Count > 0 || _lastCueText.Length > 0)
                SetSubtitleText(_cues.Count == 0 ? "" : WebVtt.TextAt(_cues, SubtitleTiming.CueTime(pos, SubtitleOffsetMs)));
            if (_session != null)
            {
                var skip = MarkerLogic.ActionAt(_session.Markers, pos, DurationMs, HasNext);
                if (skip.Kind != _lastSkip.Kind || skip.ToMs != _lastSkip.ToMs) { _lastSkip = skip; SkipChanged?.Invoke(skip); }
            }
        }

        /// <summary>
        /// Tells the server where a YouTube video or an audiobook is (the video's seconds, the book's place in the whole book), or that it
        /// is over (atEnd: watched, finished). A failure is nobody's business: the next report tries again.
        /// </summary>
        void ReportExternal(bool atEnd)
        {
            if (_externalKind == null || _mp == null && !atEnd) return;
            _lastExternalReportMs = _clock.ElapsedMilliseconds;
            if (_externalKind == PlayerSources.KindYouTube)
            {
                if (_ytLive || _titleId == null) return;
                var d = DurationMs;
                double? durS = d > 0 ? (double?)(d / 1000.0) : null;
                double pos;
                if (atEnd) { var e = YouTubePlayback.EndedPosition(durS); if (!e.HasValue) return; pos = e.Value; }
                else pos = PositionMs / 1000.0;
                if (pos <= 0) return;
                WatchForStop(_api.YouTubeProgressAsync(_titleId, pos, durS));
            }
            else if (_book != null)
            {
                var total = DurationMs;
                var at = atEnd ? total : PositionMs;
                if (at <= 0 && !atEnd) return;
                Quietly(_api.SaveBookProgressAsync(_book.Id, at, atEnd ? 1.0 : BookLogic.Percent(at, total), atEnd ? (bool?)true : null));
            }
        }

        void SendProgress(bool paused)
        {
            if (_externalKind != null) { if (!_externalEnded) ReportExternal(false); return; }
            var s = _session;
            if (!Remote(s) || _mp == null) return;
            ReportProgress(s, PositionMs, paused);
        }

        /// <summary>
        /// Sends the place. The server answers `stream_stopped` (with the admin's message) once an admin has ended the session:
        /// the player stops and says so. Any other failure is nobody's business, the next report tries again.
        /// </summary>
        async void ReportProgress(PlaySession s, long positionMs, bool paused)
        {
            try { await _api.PlaybackProgressAsync(s.Id, positionMs, paused); }
            catch (PlaybackApiException e) when (PlaybackErrors.IsStopped(e.Code)) { OnUi(() => { if (ReferenceEquals(s, _session)) Fail(PlaybackErrors.Message(e), e.Code); }); }
            catch (Exception) { }
        }

        /// <summary>
        /// For a stream that has stalled: asks the server whether an admin ended it. If so the player fails with the admin's message
        /// (and returns true), so the page does not quietly open the title again.
        /// </summary>
        public async Task<bool> FailIfStoppedAsync()
        {
            var s = _session;
            var stopped = await StoppedByServerAsync(s);
            if (stopped == null || !ReferenceEquals(s, _session)) return false;
            Fail(PlaybackErrors.Message(stopped), stopped.Code);
            return true;
        }

        /// <summary>
        /// For a stream that has stalled or failed: asks the stream's own address whether its session is over (the server
        /// answers 410 `session_ended` after a restart wiped it). True means the page should open a new session at the same place.
        /// </summary>
        public async Task<bool> SessionEndedAsync()
        {
            var url = _probeUrl;
            if (url == null || _offlinePath != null) return false;
            try { await _api.PlaybackGetTextAsync(url); }
            catch (PlaybackApiException e) when (ResumeAfterRestart.IsSessionEnded(e.Code)) { return true; }
            catch (Exception) { }
            return false;
        }

        /// <summary>A YouTube report that comes back `stream_stopped` ends the player with the admin's message; other failures are ignored.</summary>
        async void WatchForStop(Task report)
        {
            var mp = _mp;
            try { await report; }
            catch (ApiException e) when (PlaybackErrors.IsStopped(e.Code)) { OnUi(() => { if (ReferenceEquals(mp, _mp)) Fail(PlaybackErrors.Message(e.Code, e.Message), e.Code); }); }
            catch (Exception) { }
        }

        /// <summary>After the media failed: was the stream ended by an admin? Then say that, not "could not be played".</summary>
        async Task<PlaybackApiException> StoppedByServerAsync(PlaySession s)
        {
            if (_offlinePath != null) return null;
            var url = _probeUrl;
            try
            {
                // a stopped stream answers 410 to its playlist (live TV, YouTube, transcodes); a direct play to its next progress report
                if (url != null) await _api.PlaybackGetTextAsync(url);
                else if (Remote(s) && _externalKind == null) await _api.PlaybackProgressAsync(s.Id, PositionMs, false);
            }
            catch (PlaybackApiException e) when (PlaybackErrors.IsStopped(e.Code)) { return e; }
            catch (Exception) { }
            return null;
        }

        // ---------- closing ----------

        /// <summary>Stops playing, saves the place on the server and releases the player.</summary>
        public async Task StopAsync()
        {
            _openGeneration++;
            await CloseCurrentAsync(true);
            SetState(PlayerState.Idle);
        }

        async Task CloseCurrentAsync(bool final)
        {
            _tick.Stop();
            if (_externalKind != null && !_externalEnded) ReportExternal(false);   // keeps the place before the player goes
            var s = _session;
            var pos = PositionMs;
            var yt = _ytSessionId;
            ForgetExternal();
            _session = null;
            _offlinePath = null;
            _nextUp.Clear();
            TearDownPlayer();
            _lastSkip = SkipAction.None;
            if (final) { _titleId = null; _queueId = null; _audioIndex = null; _burnedSubtitleIndex = null; _activeSubtitle = null; _cues = new List<Cue>(); SetSubtitleText(""); SubtitleOffsetMs = 0; }
            if (Remote(s))
            {
                try { await _api.PlaybackStopAsync(s.Id, pos); } catch (Exception) { /* the server times idle sessions out */ }
            }
            if (yt != null)
            {
                try { await _api.YouTubeStopAsync(yt); } catch (Exception) { /* the server times idle streams out */ }
            }
        }

        void ForgetExternal()
        {
            _externalKind = null;
            _probeUrl = null;
            _ytSessionId = null;
            _yt = null;
            _ytLive = false;
            _book = null;
            _parts = null;
            _bookList = null;
            _pendingOffsetMs = -1;
            _externalEnded = false;
        }

        void TearDownPlayer()
        {
            var mp = _mp;
            _mp = null;
            _item = null;
            StopDubPoll();
            _itemOpened = false;
            _dubOn = false;
            if (mp == null) return;
            // The screen lets go of the player first: closing one that is still on the screen can take the whole app down.
            PlayerChanged?.Invoke();
            try { mp.Pause(); mp.Source = null; mp.Dispose(); } catch (Exception) { }
        }

        public void Dispose()
        {
            if (_disposed) return;
            _disposed = true;
            _openGeneration++;
            _tick.Stop();
            if (_externalKind != null && !_externalEnded) ReportExternal(false);
            var s = _session;
            var pos = PositionMs;
            var yt = _ytSessionId;
            ForgetExternal();
            _session = null;
            _nextUp.Clear();
            TearDownPlayer();
            TvMode.Reset();
            if (Remote(s)) Quietly(_api.PlaybackStopAsync(s.Id, pos));
            if (yt != null) Quietly(_api.YouTubeStopAsync(yt));
        }

        // ---------- helpers ----------

        void SetState(PlayerState s)
        {
            if (State == s) return;
            State = s;
            RunMarker.Step("state " + s);
            StateChanged?.Invoke(s);
        }

        void SetSubtitleText(string t)
        {
            t = t ?? "";
            if (t == _lastCueText) return;
            _lastCueText = t;
            SubtitleTextChanged?.Invoke(t);
        }

        void OnUi(Action a)
        {
            if (_disposed) return;
            if (_ui == null || _ui.HasThreadAccess) a();
            else { var _ = _ui.RunAsync(CoreDispatcherPriority.Normal, () => { if (!_disposed) a(); }); }
        }

        /// <summary>Fire and forget a server call that must not disturb playback when it fails.</summary>
        static async void Quietly(Task t)
        {
            try { await t; } catch (Exception) { }
        }

        public static string TrackLabel(PlayTrack t, string fallback)
        {
            var parts = new List<string>();
            if (!string.IsNullOrWhiteSpace(t.Title)) parts.Add(t.Title.Trim());
            var lang = LanguageName(t.Language);
            if (lang != null && !parts.Any(p => p.IndexOf(lang, StringComparison.OrdinalIgnoreCase) >= 0)) parts.Insert(0, lang);
            if (!string.IsNullOrWhiteSpace(t.Codec)) parts.Add(t.Codec.ToUpperInvariant());
            return parts.Count == 0 ? fallback : string.Join(" · ", parts);
        }

        public static string SubtitleLabel(SubtitleTrack t)
        {
            var parts = new List<string>();
            var lang = LanguageName(t.Language);
            if (lang != null) parts.Add(lang);
            if (!string.IsNullOrWhiteSpace(t.Title)) parts.Add(t.Title.Trim());
            if (t.Forced && !parts.Any(p => p.IndexOf("forced", StringComparison.OrdinalIgnoreCase) >= 0)) parts.Add("Forced");
            if (t.Generated != null) parts.Add("AI");
            return parts.Count == 0 ? "Subtitles" : string.Join(" · ", parts);
        }

        static string LanguageName(string code)
        {
            if (string.IsNullOrWhiteSpace(code)) return null;
            try
            {
                var c = code.Trim().ToLowerInvariant();
                var map = new Dictionary<string, string> { { "eng", "en" }, { "fre", "fr" }, { "fra", "fr" }, { "ger", "de" }, { "deu", "de" }, { "spa", "es" }, { "ita", "it" }, { "por", "pt" }, { "jpn", "ja" }, { "kor", "ko" }, { "chi", "zh" }, { "zho", "zh" }, { "rus", "ru" }, { "dut", "nl" }, { "nld", "nl" }, { "swe", "sv" }, { "pol", "pl" }, { "ara", "ar" }, { "hin", "hi" }, { "tur", "tr" } };
                string two;
                if (c.Length == 3 && map.TryGetValue(c, out two)) c = two;
                var name = new System.Globalization.CultureInfo(c).EnglishName;
                var paren = name.IndexOf(" (", StringComparison.Ordinal);
                return paren > 0 ? name.Substring(0, paren) : name;
            }
            catch (Exception) { return code; }
        }
    }
}
