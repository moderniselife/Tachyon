// The music player: one MediaPlayer playing a MediaPlaybackList (the whole queue, so tracks join up gaplessly), shared by the
// mini player, Now Playing and the Play and Shuffle buttons. Music has no play session on the server (a queue is just a list of
// addresses), so it does not go through App/Player/Engine (that is the video engine: sessions, subtitles, progress); it is the
// Xbox counterpart of AudioHub and PlaybackService in Android's audio/.
// UNVERIFIED locally: UWP builds only in CI and runs on a console or PC.
// Threading: every call and every event is on the UI thread.
using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.XboxNative.Services;
using Windows.Foundation;
using Windows.Media;
using Windows.Media.Core;
using Windows.Media.Playback;
using Windows.Storage.Streams;
using Windows.UI.Core;
using Windows.UI.Xaml;

namespace Tachyon.XboxNative.MusicScreens
{
    public sealed class MusicPlayer
    {
        public static MusicPlayer Instance { get; } = new MusicPlayer();

        readonly CoreDispatcher ui;
        readonly DispatcherTimer tick = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(500) };
        MediaPlayer player;
        MediaPlaybackList list;
        List<QueueItem> items = new List<QueueItem>();
        int index;
        bool playing;

        string sessionKey;

        MusicPlayer()
        {
            ui = Window.Current.Dispatcher;
            tick.Tick += (s, e) => Changed?.Invoke();
            // The queue was made for one profile on one server: signing out, a 401, "Switch profile" or a new server ends it, and
            // the mini player goes with it (MusicLogic.MustStop decides; the store says so from any thread).
            sessionKey = MusicLogic.SessionKey(AppSession.Store.Current);
            AppSession.Store.Changed += OnSessionChanged;
        }

        void OnSessionChanged()
        {
            var now = MusicLogic.SessionKey(AppSession.Store.Current);
            var before = System.Threading.Interlocked.Exchange(ref sessionKey, now);
            if (MusicLogic.MustStop(before, now)) OnUi(Stop);
        }

        /// <summary>What is queued, in play order (empty when nothing is).</summary>
        public IReadOnlyList<QueueItem> Items => items;
        public int Index => index;
        public bool HasMedia => items.Count > 0 && player != null;
        public bool IsPlaying => playing;
        public QueueItem Current => index >= 0 && index < items.Count ? items[index] : null;
        public long PositionMs => player == null ? 0 : (long)player.PlaybackSession.Position.TotalMilliseconds;

        public long DurationMs
        {
            get
            {
                if (player != null)
                {
                    var d = player.PlaybackSession.NaturalDuration.TotalMilliseconds;
                    if (d > 0 && d < 1e12) return (long)d;
                }
                return Current?.DurationMs ?? 0;
            }
        }

        /// <summary>Something changed (track, play or pause, position about twice a second): redraw.</summary>
        public event Action Changed;

        /// <summary>The queue ended or was stopped and cleared.</summary>
        public event Action Stopped;

        /// <summary>The last problem in plain words (a track that would not play); null when fine.</summary>
        public string Problem { get; private set; }

        /// <summary>Asks the server for the album's queue and plays it. Answers a plain sentence when it could not, else null.</summary>
        public Task<string> PlayAlbumAsync(string albumId, bool shuffle, string startTrackId = null) =>
            LoadAndPlayAsync(() => MusicQueues.AlbumAsync(AppSession.Api, albumId, shuffle, startTrackId), startTrackId);

        public Task<string> PlayPlaylistAsync(string playlistId, bool shuffle, string startTrackId = null) =>
            LoadAndPlayAsync(() => MusicQueues.PlaylistAsync(AppSession.Api, playlistId, shuffle, startTrackId), startTrackId);

        public Task<string> PlayArtistAsync(string artistId, bool shuffle) =>
            LoadAndPlayAsync(() => MusicQueues.ArtistAsync(AppSession.Api, artistId, shuffle), null);

        async Task<string> LoadAndPlayAsync(Func<Task<MusicQueue>> load, string startTrackId)
        {
            try
            {
                var q = await load();
                if (q == null || q.Items.Count == 0) return "There is nothing to play here yet.";
                Play(q.Items, MusicLogic.StartIndex(q, startTrackId));
                return null;
            }
            catch (Exception e) { return Friendly.Message(e); }
        }

        /// <summary>Replaces what plays with these tracks, starting at startIndex.</summary>
        public void Play(IList<QueueItem> queue, int startIndex)
        {
            if (queue == null || queue.Count == 0) return;
            Release();
            var session = AppSession.Store.Current;
            var built = new MediaPlaybackList { AutoRepeatEnabled = false };
            var kept = new List<QueueItem>();
            foreach (var q in queue)
            {
                // Urls.Media adds the sign-in token, and only for the person's own server
                var address = Urls.Media(session.ServerUrl, q.Url, session.Token);
                if (address == null || !Uri.TryCreate(address, UriKind.Absolute, out var uri)) continue;
                var item = new MediaPlaybackItem(MediaSource.CreateFromUri(uri));
                var props = item.GetDisplayProperties();
                props.Type = MediaPlaybackType.Music;
                props.MusicProperties.Title = q.Title ?? "";
                props.MusicProperties.Artist = q.Artist ?? "";
                props.MusicProperties.AlbumTitle = q.Album ?? "";
                var art = Urls.Media(session.ServerUrl, q.Art, session.Token, 480);
                if (art != null && Uri.TryCreate(art, UriKind.Absolute, out var artUri)) props.Thumbnail = RandomAccessStreamReference.CreateFromUri(artUri);
                item.ApplyDisplayProperties(props);
                built.Items.Add(item);
                kept.Add(q);
            }
            if (kept.Count == 0) return;
            items = kept;
            list = built;
            index = Math.Max(0, Math.Min(startIndex, kept.Count - 1));
            Problem = null;

            var mp = new MediaPlayer { AutoPlay = false, Source = list };
            mp.AudioCategory = MediaPlayerAudioCategory.Media;
            mp.CommandManager.IsEnabled = true;
            list.CurrentItemChanged += (s, a) => OnUi(() => OnItemChanged(s));
            mp.MediaFailed += (s, a) => OnUi(() => OnFailed(a.ErrorMessage));
            mp.MediaEnded += (s, a) => OnUi(OnEnded);
            mp.PlaybackSession.PlaybackStateChanged += (s, a) => OnUi(() => OnState(s.PlaybackState));
            player = mp;

            list.StartingItem = list.Items[index];
            ApplyVolume();
            mp.Play();
            tick.Start();
            Changed?.Invoke();
            MiniPlayer.Show();
        }

        // ---------- transport ----------

        public void Toggle()
        {
            if (player == null) return;
            if (playing) player.Pause(); else player.Play();
        }

        public void Pause()
        {
            if (player != null && playing) player.Pause();
        }

        public void Next()
        {
            if (list != null && index < items.Count - 1) list.MoveNext();
        }

        /// <summary>Starts the track again when more than 3 s in, else goes to the one before.</summary>
        public void Previous()
        {
            if (player == null || list == null) return;
            var target = MusicLogic.PreviousIndex(PositionMs, index, out var restart);
            if (restart) player.PlaybackSession.Position = TimeSpan.Zero;
            else list.MoveTo((uint)target);
        }

        public void SkipTo(int i)
        {
            if (list != null && i >= 0 && i < items.Count) list.MoveTo((uint)i);
        }

        public void SeekTo(long ms)
        {
            if (player == null) return;
            var d = DurationMs;
            player.PlaybackSession.Position = TimeSpan.FromMilliseconds(Math.Max(0, d > 0 ? Math.Min(ms, d) : ms));
        }

        /// <summary>Stops, forgets the queue and lets the mini player go.</summary>
        public void Stop()
        {
            Release();
            items = new List<QueueItem>();
            index = 0;
            playing = false;
            Changed?.Invoke();
            Stopped?.Invoke();
        }

        // ---------- events ----------

        void OnItemChanged(MediaPlaybackList l)
        {
            if (l != list) return;
            var i = l.CurrentItemIndex;
            if (i != uint.MaxValue && i < items.Count) index = (int)i;
            ApplyVolume();
            Changed?.Invoke();
        }

        void OnState(MediaPlaybackState s)
        {
            playing = s == MediaPlaybackState.Playing || s == MediaPlaybackState.Buffering || s == MediaPlaybackState.Opening;
            Changed?.Invoke();
        }

        void OnFailed(string message)
        {
            Problem = "This track could not be played on this device." + (string.IsNullOrEmpty(message) ? "" : " (" + message + ")");
            Changed?.Invoke();
        }

        void OnEnded()
        {
            // the last track finished: nothing more to play, so the mini player goes away
            Stop();
        }

        /// <summary>ReplayGain through the player's volume (it can only turn down).</summary>
        void ApplyVolume()
        {
            if (player != null) player.Volume = MusicLogic.GainVolume(Current?.ReplayGain);
        }

        void Release()
        {
            tick.Stop();
            var p = player;
            player = null;
            list = null;
            if (p == null) return;
            try { p.Pause(); p.Source = null; p.Dispose(); }
            catch (Exception) { /* a player that cannot be paused is being thrown away anyway */ }
        }

        void OnUi(Action a)
        {
            if (ui.HasThreadAccess) a();
            else { var _ = ui.RunAsync(CoreDispatcherPriority.Normal, () => a()); }
        }
    }
}
