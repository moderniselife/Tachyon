// The player's controls, reusable by Live TV and YouTube (see README.md in this folder): a dark scrim, the title
// and Back at the top left, a row of chips at the top right, the scrub bar and the transport (previous, -10, play,
// +10, next) at the bottom. It holds no player logic: the screen feeds it state and listens to its events.
// Ported from apps/android .../ui/PlayerScreen.kt (PlayerControls, PlayerChip, RoundControl) in the TV layout.
// UNVERIFIED locally: UWP builds only in CI.
using System;
using Tachyon.Core.PlayerUi;
using Tachyon.XboxNative.Design;
using Windows.Foundation;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Shapes;

namespace Tachyon.XboxNative.Player.Controls
{
    public sealed class PlayerChrome : Grid
    {
        /// <summary>The Back button (or B, handled by the shell) was used.</summary>
        public event Action BackClicked;
        public event Action PlayPauseClicked;
        /// <summary>The -10 / +10 buttons: the amount in ms.</summary>
        public event Action<long> SeekByClicked;
        public event Action PreviousClicked;
        public event Action NextClicked;

        public Button BackButton { get; private set; }
        public Button PlayButton { get; private set; }
        public Button PreviousButton { get; private set; }
        public Button NextButton { get; private set; }
        public PlayerScrubber Scrubber { get; private set; }
        /// <summary>The chips at the top right. Add yours with <see cref="Chip"/>; clear and refill when what is on offer changes.</summary>
        public StackPanel TopChips { get; private set; }
        /// <summary>The row of round buttons; Live TV may add its own (channel up / down) next to these.</summary>
        public StackPanel Transport { get; private set; }

        readonly TextBlock heading = Kit.Text("", 32, "InkBrush", true);
        readonly TextBlock subheading = Kit.Text("", 24, "Ink2Brush");
        readonly TextBlock positionText = Kit.Text("0:00", 24, "Ink2Brush");
        readonly TextBlock durationText = Kit.Text("0:00", 24, "Ink2Brush");
        readonly Border scrubCapsule;
        readonly Button rewind, forward;
        bool playing;

        public PlayerChrome()
        {
            var scrim = new LinearGradientBrush { StartPoint = new Point(0, 0), EndPoint = new Point(0, 1) };
            scrim.GradientStops.Add(new GradientStop { Color = Ui.Color(0x80000000), Offset = 0 });
            scrim.GradientStops.Add(new GradientStop { Color = Ui.Color(0x00000000), Offset = 0.45 });
            scrim.GradientStops.Add(new GradientStop { Color = Ui.Color(0x99000000), Offset = 1 });
            Children.Add(new Rectangle { Fill = scrim, IsHitTestVisible = false });
            XYFocusKeyboardNavigation = XYFocusKeyboardNavigationMode.Enabled;

            // top left: Back and the title
            BackButton = Chip("Back");
            BackButton.Click += (s, e) => { var h = BackClicked; if (h != null) h(); };
            heading.MaxWidth = 760;
            subheading.MaxWidth = 760;
            subheading.Visibility = Visibility.Collapsed;
            var titles = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
            titles.Children.Add(heading);
            titles.Children.Add(subheading);
            var left = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 20 };
            left.Children.Add(BackButton);
            left.Children.Add(titles);
            Children.Add(Capsule(left, HorizontalAlignment.Left, VerticalAlignment.Top, new Thickness(96, 40, 0, 0), new Thickness(8, 8, 36, 8)));

            // top right: the chips
            TopChips = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            Children.Add(Capsule(TopChips, HorizontalAlignment.Right, VerticalAlignment.Top, new Thickness(0, 40, 96, 0), new Thickness(8)));

            // bottom: scrub bar, then the transport
            var bottom = new StackPanel { VerticalAlignment = VerticalAlignment.Bottom, HorizontalAlignment = HorizontalAlignment.Center, Spacing = 20, Margin = new Thickness(96, 0, 96, 56) };
            Scrubber = new PlayerScrubber { HorizontalAlignment = HorizontalAlignment.Stretch };
            var bar = new Grid { ColumnSpacing = 24, Width = 1500 };
            bar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            bar.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            bar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            positionText.VerticalAlignment = VerticalAlignment.Center;
            durationText.VerticalAlignment = VerticalAlignment.Center;
            bar.Children.Add(positionText);
            Grid.SetColumn(Scrubber, 1);
            bar.Children.Add(Scrubber);
            Grid.SetColumn(durationText, 2);
            bar.Children.Add(durationText);
            scrubCapsule = Capsule(bar, HorizontalAlignment.Center, VerticalAlignment.Bottom, new Thickness(0), new Thickness(36, 6, 36, 6));
            bottom.Children.Add(scrubCapsule);

            Transport = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12, VerticalAlignment = VerticalAlignment.Center };
            PreviousButton = Chip("Previous");
            PreviousButton.Visibility = Visibility.Collapsed;
            PreviousButton.Click += (s, e) => { var h = PreviousClicked; if (h != null) h(); };
            rewind = Round(Kit.Text("-10", 24, "InkBrush", true), false);
            rewind.Click += (s, e) => { var h = SeekByClicked; if (h != null) h(-10000); };
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(rewind, "Back 10 seconds");
            PlayButton = Round(PlayerGlyphs.Make("Pause", Kit.Brush("GroundBrush"), 30), true);
            PlayButton.Click += (s, e) => { var h = PlayPauseClicked; if (h != null) h(); };
            forward = Round(Kit.Text("+10", 24, "InkBrush", true), false);
            forward.Click += (s, e) => { var h = SeekByClicked; if (h != null) h(10000); };
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(forward, "Forward 10 seconds");
            NextButton = Chip("Next");
            NextButton.Visibility = Visibility.Collapsed;
            NextButton.Click += (s, e) => { var h = NextClicked; if (h != null) h(); };
            Transport.Children.Add(PreviousButton);
            Transport.Children.Add(rewind);
            Transport.Children.Add(PlayButton);
            Transport.Children.Add(NextButton); // one Right from Play
            Transport.Children.Add(forward);
            var transportCapsule = Capsule(Transport, HorizontalAlignment.Center, VerticalAlignment.Bottom, new Thickness(0), new Thickness(10));
            bottom.Children.Add(transportCapsule);
            Children.Add(bottom);
            SetPlaying(false);
        }

        // ---- what the screen feeds in ----

        public string Heading
        {
            get { return heading.Text; }
            set { heading.Text = value ?? ""; }
        }

        public string Subheading
        {
            get { return subheading.Text; }
            set { subheading.Text = value ?? ""; subheading.Visibility = string.IsNullOrEmpty(value) ? Visibility.Collapsed : Visibility.Visible; }
        }

        /// <summary>Hide the scrub bar and the clock (live TV has none).</summary>
        public bool ShowScrubber
        {
            get { return scrubCapsule.Visibility == Visibility.Visible; }
            set { scrubCapsule.Visibility = value ? Visibility.Visible : Visibility.Collapsed; }
        }

        /// <summary>Show the -10 / +10 buttons (not for live TV).</summary>
        public bool ShowSeekButtons
        {
            get { return rewind.Visibility == Visibility.Visible; }
            set { rewind.Visibility = forward.Visibility = value ? Visibility.Visible : Visibility.Collapsed; }
        }

        public bool ShowPrevious { set { PreviousButton.Visibility = value ? Visibility.Visible : Visibility.Collapsed; } }
        public bool ShowNext { set { NextButton.Visibility = value ? Visibility.Visible : Visibility.Collapsed; } }

        public void SetPlaying(bool isPlaying)
        {
            playing = isPlaying;
            PlayButton.Content = PlayerGlyphs.Make(playing ? "Pause" : "Play", Kit.Brush("GroundBrush"), 30);
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(PlayButton, playing ? "Pause" : "Play");
        }

        public void SetClock(long positionMs, long durationMs)
        {
            positionText.Text = PlayerClock.Format(positionMs);
            durationText.Text = PlayerClock.Format(durationMs);
            Scrubber.SetPosition(positionMs, durationMs);
        }

        /// <summary>Puts focus on the play button (where it belongs when the controls appear).</summary>
        public bool FocusPlay() { return PlayButton.Focus(FocusState.Programmatic); }

        // ---- builders other screens use for their own buttons ----

        /// <summary>A text chip in the capsules (Audio, Subtitles, ...).</summary>
        public static Button Chip(string label, bool selected = false)
        {
            var b = Kit.Button(label, "TextButtonStyle");
            b.Foreground = Kit.Brush("InkBrush");
            b.FontSize = 24;
            b.Padding = new Thickness(28, 0, 28, 0);
            b.MinHeight = 56;
            SetChipSelected(b, selected);
            return b;
        }

        /// <summary>A lit chip (a party is running, a speed is chosen).</summary>
        public static void SetChipSelected(Button chip, bool selected)
        {
            chip.Background = selected ? Kit.Brush("AccentSoftBrush") : Ui.Brush(0x00000000);
        }

        /// <summary>A round button: white when primary (play), frosted otherwise.</summary>
        public static Button Round(UIElement content, bool primary)
        {
            var b = Kit.Button(content, primary ? "PrimaryButtonStyle" : "IconButtonStyle");
            b.Width = 64; b.Height = 64; b.Padding = new Thickness(0);
            if (!primary) b.Background = Ui.Brush(0x1FFFFFFF);
            return b;
        }

        static Border Capsule(UIElement content, HorizontalAlignment h, VerticalAlignment v, Thickness margin, Thickness padding)
        {
            var glass = new GlassPanel { Plain = Services.PlaySafe.Step >= Tachyon.Core.Diagnostics.PlaySafety.PlainScreen, CornerRadius = new CornerRadius(48), Padding = padding, Content = content };
            var host = new Border { Child = glass, HorizontalAlignment = h, VerticalAlignment = v, Margin = margin };
            return host;
        }
    }
}
