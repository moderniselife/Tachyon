// The in-app mini player on a Windows PC: the playing video shrunk to a small floating window above the page frame, so the
// person can browse while it plays (the same idea as the web app's mini player). The PlaybackEngine (and with it the player, the
// server session and the progress reports) is handed over from the player screen to here and back, never restarted.
// Mouse and keyboard only: a console has no browsing while a film plays, so the player offers no Minimise there.
// UNVERIFIED locally: UWP builds only in CI (and it was never run on a Windows PC).
using System;
using System.Threading.Tasks;
using Tachyon.Core.Design;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Player.Controls;
using Tachyon.XboxNative.Player.Engine;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.Player
{
    /// <summary>Owns the one mini player: Minimise hands a playing engine here, Expand or the player screen takes it back, Close ends the play.</summary>
    internal static class MiniVideo
    {
        static MiniVideoView view;
        static PlaybackEngine engine;
        static PlayerArgs args;
        static bool hooked;

        public static bool IsActive => engine != null;

        /// <summary>Whether the player screen should offer Minimise for what is playing now.</summary>
        public static bool CanMinimise(bool isOffline, bool inParty, bool isBook) =>
            MiniVideoLogic.CanMinimise(PcInput.IsXbox, isOffline, inParty, isBook);

        /// <summary>Takes over a playing engine from the player screen (which has let go of it) and floats it.</summary>
        public static void Minimise(PlaybackEngine playing, PlayerArgs playArgs, string title)
        {
            var shell = ShellPage.Current;
            if (shell == null || playing == null) { Stop(playing); return; }
            Close();   // only ever one
            engine = playing;
            args = playArgs;
            view = new MiniVideoView(playing, title);
            view.ExpandClicked += Expand;
            view.CloseClicked += Close;
            engine.Ended += Close;
            engine.StateChanged += OnState;
            if (!hooked) { hooked = true; shell.ContentHost.Navigated += OnNavigated; }
            shell.SetMiniVideo(view);
        }

        /// <summary>
        /// The player screen opened with these arguments: if it is the play that was minimised, hand the engine back (still playing);
        /// if it is something else, the minimised play ends first. Null when there is nothing to take back.
        /// </summary>
        public static PlaybackEngine Adopt(PlayerArgs wanted)
        {
            if (engine == null) return null;
            if (!ReferenceEquals(wanted, args)) { Close(); return null; }
            var e = engine;
            Release();
            return e;
        }

        static void Expand()
        {
            if (engine == null) return;
            ShellPage.Current?.Go(RouteTable.Player, args);   // the player screen calls Adopt as it opens
        }

        /// <summary>Ends the play: stops it on the server (as leaving the player does) and removes the window.</summary>
        public static void Close()
        {
            if (engine == null) return;
            var e = engine;
            Release();
            Stop(e);
        }

        static void Release()
        {
            engine.Ended -= Close;
            engine.StateChanged -= OnState;
            engine = null;
            args = null;
            view.Detach();
            view = null;
            ShellPage.Current?.SetMiniVideo(null);
        }

        static void Stop(PlaybackEngine e)
        {
            if (e == null) return;
            var _ = StopAsync(e);
        }

        static async Task StopAsync(PlaybackEngine e)
        {
            try { await e.StopAsync(); } catch (Exception) { }
            e.Dispose();
        }

        /// <summary>It failed while small: show the full player, which says what happened and offers Try again.</summary>
        static void OnState(PlayerState st)
        {
            if (st == PlayerState.Failed) Expand();
        }

        /// <summary>Signing out or changing profile ends the play (it belongs to the profile that started it).</summary>
        static void OnNavigated(object sender, NavigationEventArgs e)
        {
            var route = ShellPage.Current?.Place?.Route;
            if (route == RouteTable.Auth || route == RouteTable.Profiles) Close();
        }
    }

    /// <summary>The floating window: the picture, the subtitle line, and Play / Pause, Expand and Close. Drag it anywhere; click the picture to expand.</summary>
    internal sealed class MiniVideoView : UserControl
    {
        public event Action ExpandClicked;
        public event Action CloseClicked;

        readonly PlaybackEngine engine;
        readonly MediaPlayerElement video = new MediaPlayerElement { AreTransportControlsEnabled = false, Stretch = Stretch.Uniform, IsTabStop = false };
        readonly TextBlock caption;
        readonly Button toggle;
        readonly Grid root = new Grid { Background = new SolidColorBrush(Windows.UI.Colors.Black), ManipulationMode = ManipulationModes.TranslateX | ManipulationModes.TranslateY };
        readonly Action playerChanged;
        readonly Action<string> subtitleChanged;
        readonly Action<PlayerState> stateChanged;
        double x, y;
        bool placed, dragged;

        public MiniVideoView(PlaybackEngine engine, string title)
        {
            this.engine = engine;
            var size = MiniVideoLogic.Size(Window.Current.Bounds.Width);
            Width = size.Width;
            Height = size.Height;
            root.Children.Add(video);

            caption = Kit.Text("", 18, "InkBrush");
            caption.TextWrapping = TextWrapping.Wrap;
            caption.TextAlignment = TextAlignment.Center;
            caption.HorizontalAlignment = HorizontalAlignment.Center;
            caption.VerticalAlignment = VerticalAlignment.Bottom;
            caption.Margin = new Thickness(8, 0, 8, 52);
            caption.IsHitTestVisible = false;
            root.Children.Add(caption);

            // the strip along the bottom: the title, then Play / Pause, Expand, Close
            var strip = new Grid { VerticalAlignment = VerticalAlignment.Bottom, Background = new SolidColorBrush(Ui.Color(0xB3000000)), Padding = new Thickness(10, 4, 4, 4) };
            strip.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            strip.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var name = Kit.Text(title ?? "", 18, "InkBrush");
            name.VerticalAlignment = VerticalAlignment.Center;
            name.IsHitTestVisible = false;
            strip.Children.Add(name);
            var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 2 };
            Grid.SetColumn(buttons, 1);
            toggle = Small("Pause", "Play or pause");
            toggle.Click += (s, e) => engine.TogglePlayPause();
            var expand = Small("Expand", "Back to the full player");
            expand.Click += (s, e) => { var h = ExpandClicked; if (h != null) h(); };
            var close = Small("Close", "Close the mini player and stop");
            close.Click += (s, e) => { var h = CloseClicked; if (h != null) h(); };
            buttons.Children.Add(toggle);
            buttons.Children.Add(expand);
            buttons.Children.Add(close);
            strip.Children.Add(buttons);
            root.Children.Add(strip);

            Content = root;
            RoundedClip.Apply(root, 12);
            root.ManipulationDelta += OnDrag;
            root.ManipulationStarting += (s, e) => dragged = false;
            root.Tapped += (s, e) => { if (dragged) { dragged = false; return; } var h = ExpandClicked; if (h != null) h(); };
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(this, "Mini player");

            // follow the engine: a new player for each title, its state, its subtitle line
            playerChanged = () => video.SetMediaPlayer(this.engine.MediaPlayer);
            subtitleChanged = t => caption.Text = t ?? "";
            stateChanged = st => toggle.Content = st == PlayerState.Playing || st == PlayerState.Opening || st == PlayerState.Buffering ? "Pause" : "Play";
            engine.PlayerChanged += playerChanged;
            engine.SubtitleTextChanged += subtitleChanged;
            engine.StateChanged += stateChanged;
            video.SetMediaPlayer(engine.MediaPlayer);
            stateChanged(engine.State);

            Loaded += (s, e) => { if (!placed) Place(); };
            Window.Current.SizeChanged += OnWindowSized;
        }

        static Button Small(string label, string automationName)
        {
            var b = PlayerChrome.Chip(label);
            b.FontSize = 18;
            b.MinHeight = 36;
            b.Padding = new Thickness(10, 0, 10, 0);
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(b, automationName);
            return b;
        }

        void Place()
        {
            var b = Window.Current.Bounds;
            var r = MiniVideoLogic.Start(b.Width, b.Height);
            Move(r.X, r.Y);
            placed = true;
        }

        void Move(double nx, double ny)
        {
            var b = Window.Current.Bounds;
            var r = MiniVideoLogic.Clamp(nx, ny, Width, Height, b.Width, b.Height);
            x = r.X; y = r.Y;
            Canvas.SetLeft(this, x);
            Canvas.SetTop(this, y);
        }

        void OnDrag(object sender, ManipulationDeltaRoutedEventArgs e)
        {
            if (Math.Abs(e.Cumulative.Translation.X) + Math.Abs(e.Cumulative.Translation.Y) > 6) dragged = true;
            Move(x + e.Delta.Translation.X, y + e.Delta.Translation.Y);
        }

        void OnWindowSized(object sender, Windows.UI.Core.WindowSizeChangedEventArgs e) => Move(x, y);

        /// <summary>Lets go of the engine (it is going back to the player screen, or stopping).</summary>
        public void Detach()
        {
            engine.PlayerChanged -= playerChanged;
            engine.SubtitleTextChanged -= subtitleChanged;
            engine.StateChanged -= stateChanged;
            Window.Current.SizeChanged -= OnWindowSized;
            video.SetMediaPlayer(null);
        }
    }
}
