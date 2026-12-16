using System;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.Core.PlayerUi;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Player.Controls;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.Media.Core;
using Windows.Media.Playback;
using Windows.Media.Streaming.Adaptive;
using Windows.System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.YouTubeScreens
{
    /// <summary>
    /// Plays a YouTube video, or a title's trailer (the route "youtube-play"; the parameter is the video key): asks the server for the
    /// stream (POST /youtube/videos/{id}/play), plays it with the player's own controls (the title player opens titles, which a
    /// YouTube video is not), reports where it is every 15 seconds, and gives the stream back on leaving
    /// (YouTubePlayerScreen in Android's ui/YouTube.kt). If the server restarts it says so and carries on from the same place.
    /// </summary>
    public sealed class YouTubePlayerPage : Page
    {
        readonly Grid root = new Grid { Background = new SolidColorBrush(Windows.UI.Colors.Black) };
        readonly MediaPlayerElement video = new MediaPlayerElement { AreTransportControlsEnabled = false, Stretch = Stretch.Uniform, IsTabStop = false };
        readonly Grid surface = new Grid { Background = new SolidColorBrush(Windows.UI.Colors.Transparent) };
        readonly Spinner spinner = new Spinner();
        readonly TextBlock loadingText = new TextBlock { Text = "Getting the video from YouTube", FontSize = 26, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 150, 0, 0) };
        readonly PlayerChrome chrome = new PlayerChrome();
        readonly RestartingView restarting = new RestartingView();
        readonly PlayerStatusView status = new PlayerStatusView();
        readonly DispatcherTimer tick = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(250) };
        readonly ControlsState controls = new ControlsState();
        readonly System.Diagnostics.Stopwatch clock = System.Diagnostics.Stopwatch.StartNew();
        readonly CancellationTokenSource life = new CancellationTokenSource();

        string videoId;
        YouTubePlay play;
        MediaPlayer player;
        ApiClient api;
        double lastPosS;
        long lastReportMs, bufferingSinceMs;
        bool gone, ended, restartLoop, checking;
        Button channelChip;

        public YouTubePlayerPage()
        {
            NavigationCacheMode = NavigationCacheMode.Disabled;
            loadingText.Foreground = (Brush)Application.Current.Resources["Ink2Brush"];
            root.Children.Add(video);
            root.Children.Add(surface);
            root.Children.Add(spinner);
            root.Children.Add(loadingText);
            root.Children.Add(chrome);
            root.Children.Add(restarting);
            root.Children.Add(status);
            Content = root;
            IsTabStop = true;
            chrome.ShowPrevious = false;
            chrome.ShowNext = false;
            chrome.BackClicked += Leave;
            chrome.PlayPauseClicked += () => { TogglePlay(); Poke(); };
            chrome.SeekByClicked += d => { SeekBy(d); Poke(); };
            chrome.Scrubber.SeekRequested += ms => { SeekToMs(ms); Poke(); };
            restarting.LeaveClicked += Leave;
            status.BackClicked += Leave;
            status.RetryClicked += () => { status.Hide(); _ = StartAsync(lastPosS > 0 ? lastPosS : (double?)null); };
            surface.Tapped += (s, e) => { if (controls.Visible && Playing) { controls.Hide(); ApplyControls(); } else Poke(); };
            KeyDown += OnKeyDown;
            PreviewKeyDown += (s, e) => Poke();
            tick.Tick += (s, e) => OnTick();
        }

        bool Playing => player != null && player.PlaybackSession.PlaybackState == MediaPlaybackState.Playing;
        bool Live => play != null && play.Live;

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            ShellPage.Current?.SetBarVisible(false);
            api = AppSession.Api;
            videoId = YouTubePlayback.VideoId(e.Parameter);
            controls.Poke(clock.ElapsedMilliseconds);
            ApplyControls();
            tick.Start();
            if (videoId == null) { spinner.Visibility = Visibility.Collapsed; loadingText.Visibility = Visibility.Collapsed; status.Show("That video can't be opened."); return; }
            var _ = StartAsync(null);
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            gone = true;
            tick.Stop();
            life.Cancel();
            Report(ended);
            var session = play == null ? null : play.Id;
            Close();
            if (session != null) { var a = api; var _ = Task.Run(async () => { try { await a.YouTubeStopAsync(session); } catch (Exception) { } }); }
        }

        // ---- starting ----

        async Task StartAsync(double? fromS)
        {
            spinner.Visibility = Visibility.Visible;
            loadingText.Visibility = Visibility.Visible;
            try
            {
                var p = await api.YouTubePlayAsync(videoId, false, fromS, null, life.Token);
                if (gone) { try { await api.YouTubeStopAsync(p.Id); } catch (Exception) { } return; }
                if (play != null && play.Id != p.Id) { var old = play.Id; var _ = Task.Run(async () => { try { await api.YouTubeStopAsync(old); } catch (Exception) { } }); }
                play = p;
                await OpenAsync(p);
            }
            catch (Exception e)
            {
                if (gone) return;
                if (!await ServerUp()) { BeginRestart(); return; }
                spinner.Visibility = Visibility.Collapsed;
                loadingText.Visibility = Visibility.Collapsed;
                status.Show(Friendly.Message(e));
                ApplyControls();
            }
        }

        async Task OpenAsync(YouTubePlay p)
        {
            var s = AppSession.Store.Current;
            // the session id in the address is its credential; Urls.Media adds the token only for the person's own server
            var uri = new Uri(Urls.Media(s.ServerUrl, p.HlsUrl, s.Token) ?? p.HlsUrl);
            var made = await AdaptiveMediaSource.CreateFromUriAsync(uri);
            if (gone) return;
            if (made.Status != AdaptiveMediaSourceCreationStatus.Success)
            {
                spinner.Visibility = Visibility.Collapsed;
                loadingText.Visibility = Visibility.Collapsed;
                status.Show("The video could not be opened (" + made.Status + ").");
                return;
            }
            Close();
            var item = new MediaPlaybackItem(MediaSource.CreateFromAdaptiveMediaSource(made.MediaSource));
            var meta = item.GetDisplayProperties();
            meta.Type = Windows.Media.MediaPlaybackType.Video;
            meta.VideoProperties.Title = p.Video.Title ?? "";
            meta.VideoProperties.Subtitle = p.Video.Channel ?? "";
            item.ApplyDisplayProperties(meta);
            var mp = new MediaPlayer { AutoPlay = true, Source = item };
            mp.MediaOpened += (a, b) => OnUi(() => { spinner.Visibility = Visibility.Collapsed; loadingText.Visibility = Visibility.Collapsed; });
            mp.MediaEnded += (a, b) => OnUi(OnEnded);
            mp.MediaFailed += (a, b) => OnUi(async () =>
            {
                if (lastPosS <= 0 && !Live) lastPosS = 0;
                if (!await ServerUp()) { BeginRestart(); return; }
                spinner.Visibility = Visibility.Collapsed;
                status.Show("This video could not be played on this device.");
                ApplyControls();
            });
            mp.PlaybackSession.PlaybackStateChanged += (a, b) => OnUi(() => { chrome.SetPlaying(Playing); if (!Playing) Report(false); });
            player = mp;
            video.SetMediaPlayer(mp);
            chrome.Heading = p.Video.Title ?? "";
            chrome.Subheading = p.Video.Channel ?? "";
            chrome.ShowScrubber = !p.Live;
            chrome.ShowSeekButtons = !p.Live;
            BuildChips(p);
            lastReportMs = clock.ElapsedMilliseconds;
            ended = false;
            Poke();
        }

        void BuildChips(YouTubePlay p)
        {
            chrome.TopChips.Children.Clear();
            channelChip = null;
            if (string.IsNullOrEmpty(p.Video.ChannelId)) return;
            var id = p.Video.ChannelId;
            channelChip = PlayerChrome.Chip("Channel");
            channelChip.Click += (s, e) => ShellPage.Current.Go(RouteTable.YouTubeChannel, id);
            chrome.TopChips.Children.Add(channelChip);
        }

        void Close()
        {
            var p = player;
            player = null;
            video.SetMediaPlayer(null);
            if (p == null) return;
            try { p.Pause(); p.Source = null; p.Dispose(); } catch (Exception) { }
        }

        void OnUi(Action a)
        {
            var _ = Dispatcher.RunAsync(Windows.UI.Core.CoreDispatcherPriority.Normal, () => { if (!gone) a(); });
        }

        // ---- transport ----

        void TogglePlay()
        {
            if (player == null) return;
            if (Playing) player.Pause(); else player.Play();
        }

        void SeekBy(long deltaMs)
        {
            if (player == null || Live) return;
            var s = player.PlaybackSession;
            SeekToMs((long)s.Position.TotalMilliseconds + deltaMs);
        }

        void SeekToMs(long ms)
        {
            if (player == null || Live) return;
            var s = player.PlaybackSession;
            var max = (long)s.NaturalDuration.TotalMilliseconds;
            player.PlaybackSession.Position = TimeSpan.FromMilliseconds(Math.Max(0, max > 0 ? Math.Min(ms, max) : ms));
        }

        void OnEnded()
        {
            ended = true;
            Report(true);
            chrome.SetPlaying(false);
            Poke();
        }

        // ---- progress ----

        double? DurationS
        {
            get
            {
                if (play != null && play.DurationMs.HasValue) return play.DurationMs.Value / 1000.0;
                if (player != null && player.PlaybackSession.NaturalDuration.TotalSeconds > 0) return player.PlaybackSession.NaturalDuration.TotalSeconds;
                return null;
            }
        }

        void Report(bool atEnd)
        {
            if (play == null || Live || videoId == null) return;
            double pos;
            if (atEnd) { var d = YouTubePlayback.EndedPosition(DurationS); if (!d.HasValue) return; pos = d.Value; }
            else if (player != null) pos = player.PlaybackSession.Position.TotalSeconds;
            else return;
            if (pos <= 0) return;
            if (!atEnd) lastPosS = pos;
            lastReportMs = clock.ElapsedMilliseconds;
            var a = api; var id = videoId; var dur = DurationS;
            var _ = Task.Run(async () => { try { await a.YouTubeProgressAsync(id, pos, dur); } catch (Exception) { } });
        }

        // ---- the controls ----

        void Poke()
        {
            if (gone) return;
            var was = controls.Visible;
            controls.Poke(clock.ElapsedMilliseconds);
            if (!was) ApplyControls();
        }

        void ApplyControls()
        {
            if (gone) return;
            var blocked = status.Visibility == Visibility.Visible || restarting.Visibility == Visibility.Visible;
            var show = controls.Visible && !blocked;
            var was = chrome.Visibility == Visibility.Visible;
            chrome.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
            if (show && player != null) chrome.SetClock((long)player.PlaybackSession.Position.TotalMilliseconds, (long)(DurationS.GetValueOrDefault() * 1000));
            if (blocked) return;
            if (show) { if (!was) chrome.FocusPlay(); }
            else if (was) Focus(FocusState.Programmatic);
        }

        void OnTick()
        {
            if (gone) return;
            var now = clock.ElapsedMilliseconds;
            if (player != null)
            {
                if (controls.Tick(now, Playing, false)) ApplyControls();
                else if (chrome.Visibility == Visibility.Visible) chrome.SetClock((long)player.PlaybackSession.Position.TotalMilliseconds, (long)(DurationS.GetValueOrDefault() * 1000));
                if (YouTubePlayback.ReportDue(now, lastReportMs, Playing, Live)) Report(false);
                // stuck loading in the middle of a video: maybe the server has gone
                var state = player.PlaybackSession.PlaybackState;
                if (state == MediaPlaybackState.Buffering || state == MediaPlaybackState.Opening)
                {
                    if (bufferingSinceMs == 0) bufferingSinceMs = now;
                    else if (!checking && now - bufferingSinceMs > 10000) { checking = true; var _ = CheckStallAsync(); }
                }
                else bufferingSinceMs = 0;
            }
        }

        async Task CheckStallAsync()
        {
            try { if (!await ServerUp()) BeginRestart(); }
            finally { bufferingSinceMs = 0; checking = false; }
        }

        async Task<bool> ServerUp()
        {
            try { return await api.PlayerServerUpAsync(life.Token); } catch (Exception) { return true; }
        }

        /// <summary>The server went away (a restart or an update): say so calmly, and start the video again from the same place when it answers.</summary>
        void BeginRestart()
        {
            if (restartLoop || gone) return;
            restartLoop = true;
            var at = lastPosS;
            Close();
            spinner.Visibility = Visibility.Collapsed;
            loadingText.Visibility = Visibility.Collapsed;
            restarting.Show((long)(at * 1000), play == null ? null : play.Video.Title);
            ApplyControls();
            var _ = WaitForServerAsync(at);
        }

        async Task WaitForServerAsync(double atS)
        {
            try
            {
                while (!gone)
                {
                    await Task.Delay(3000, life.Token);
                    if (await api.PlayerServerUpAsync(life.Token))
                    {
                        restarting.Hide();
                        restartLoop = false;
                        ApplyControls();
                        await StartAsync(atS > 0 ? atS : (double?)null);
                        return;
                    }
                }
            }
            catch (Exception) { }
            restartLoop = false;
        }

        void Leave()
        {
            if (gone) return;
            if (!ShellPage.Current.GoBack()) ShellPage.Current.GoTop(RouteTable.Home);
        }

        void OnKeyDown(object sender, KeyRoutedEventArgs e)
        {
            if (status.Visibility == Visibility.Visible || restarting.Visibility == Visibility.Visible) return;
            var k = e.Key;
            var onPage = ReferenceEquals(FocusManager.GetFocusedElement(), this);
            switch (k)
            {
                case (VirtualKey)250:   // a remote's play key (UWP's VirtualKey has no name for it)
                case (VirtualKey)179:   // the keyboard's play / pause key
                case VirtualKey.Pause:
                    TogglePlay(); Poke(); e.Handled = true; return;
                case VirtualKey.GamepadRightShoulder: SeekBy(30000); e.Handled = true; return;
                case VirtualKey.GamepadLeftShoulder: SeekBy(-10000); e.Handled = true; return;
                case VirtualKey.GamepadMenu:
                case VirtualKey.GamepadView: Poke(); e.Handled = true; return;
            }
            if (onPage || !controls.Visible)
            {
                if (k == VirtualKey.Enter || k == VirtualKey.GamepadA || k == VirtualKey.Space) { if (onPage) { TogglePlay(); Poke(); e.Handled = true; } return; }
                if (k == VirtualKey.Left || k == VirtualKey.GamepadDPadLeft) { SeekBy(-10000); e.Handled = true; return; }
                if (k == VirtualKey.Right || k == VirtualKey.GamepadDPadRight) { SeekBy(10000); e.Handled = true; return; }
            }
        }
    }
}
