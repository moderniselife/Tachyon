// The smaller things drawn over the video: subtitles, the skip button, the Up next card, banners, and the two
// full-screen states (the server is restarting, can't play this). All are plain controls the screen shows and hides.
// Ported from apps/android .../ui/PlayerScreen.kt (skip, next card, EpisodeNoteBanner, RestartNoticeBanner,
// ServerRestarting) and apps/apple Shared/NextUpView.swift. UNVERIFIED locally: UWP builds only in CI.
using System;
using System.Linq;
using Tachyon.Core.Playback;
using Tachyon.Core.PlayerUi;
using Tachyon.XboxNative.Design;
using Windows.Foundation;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Media.Animation;

namespace Tachyon.XboxNative.Player.Controls
{
    /// <summary>The subtitle line (the app draws it so it can be moved in time): white on a dark box, bottom centre.
    /// These overlays are Grids, not Borders: Border is sealed in UWP, and Grid draws the same box.</summary>
    public sealed class SubtitleOverlay : Grid
    {
        readonly TextBlock text = Kit.Text("", 44, "InkBrush");

        public SubtitleOverlay()
        {
            IsHitTestVisible = false;
            HorizontalAlignment = HorizontalAlignment.Center;
            VerticalAlignment = VerticalAlignment.Bottom;
            Margin = new Thickness(96, 0, 96, 96);
            Background = Ui.Brush(0xB0000000);
            CornerRadius = new CornerRadius(12);
            Padding = new Thickness(24, 8, 24, 10);
            text.TextWrapping = TextWrapping.Wrap;
            text.TextAlignment = TextAlignment.Center;
            text.TextTrimming = TextTrimming.None;
            text.MaxWidth = 1500;
            Children.Add(text);
            Visibility = Visibility.Collapsed;
        }

        public void SetText(string t)
        {
            text.Text = t ?? "";
            Visibility = string.IsNullOrEmpty(t) ? Visibility.Collapsed : Visibility.Visible;
        }

        /// <summary>Lift the line above the controls while they show.</summary>
        public void SetLifted(bool lifted)
        {
            Margin = new Thickness(96, 0, 96, lifted ? 330 : 96);
        }
    }

    /// <summary>A short message in a dark box (episode skipped, the server restarts soon, "+10 s"). Never takes focus.</summary>
    public sealed class PlayerBanner : Grid
    {
        readonly TextBlock text = Kit.Text("", 24, "InkBrush");
        readonly DispatcherTimer timer = new DispatcherTimer();

        public PlayerBanner()
        {
            IsHitTestVisible = false;
            Background = Ui.Brush(0xD10E1018);
            CornerRadius = new CornerRadius(16);
            Padding = new Thickness(24, 12, 24, 12);
            HorizontalAlignment = HorizontalAlignment.Center;
            text.TextWrapping = TextWrapping.Wrap;
            text.TextAlignment = TextAlignment.Center;
            text.TextTrimming = TextTrimming.None;
            text.MaxWidth = 900;
            Children.Add(text);
            Visibility = Visibility.Collapsed;
            timer.Tick += (s, e) => { timer.Stop(); Visibility = Visibility.Collapsed; };
        }

        /// <summary>Shows the message; for <paramref name="forMs"/> ms, or until <see cref="Hide"/> when 0.</summary>
        public void Show(string message, int forMs = 0)
        {
            text.Text = message ?? "";
            Visibility = string.IsNullOrEmpty(message) ? Visibility.Collapsed : Visibility.Visible;
            timer.Stop();
            if (forMs > 0 && Visibility == Visibility.Visible) { timer.Interval = TimeSpan.FromMilliseconds(forMs); timer.Start(); }
        }

        public void Hide() { timer.Stop(); Visibility = Visibility.Collapsed; }
    }

    /// <summary>
    /// The server update vote in the "restart coming" banner: what waits, and the choices (Now, In 1 hour ...) in the
    /// viewer's own time as buttons. Never takes focus by itself (A would pause the video); the page sends Up here
    /// while the vote is open and Back brings the focus back.
    /// </summary>
    public sealed class UpdateVoteBanner : Grid
    {
        public event Action<string> ChoiceClicked;

        readonly TextBlock line = Kit.Text("", 24, "InkBrush");
        readonly TextBlock changes = Kit.Text("", 20, "Ink2Brush");
        readonly VariableSizedWrapGrid choices = new VariableSizedWrapGrid { Orientation = Orientation.Horizontal, ItemWidth = 330, ItemHeight = 76, HorizontalAlignment = HorizontalAlignment.Center };
        string signature = "";

        public UpdateVoteBanner()
        {
            Background = Ui.Brush(0xE60E1018);
            CornerRadius = new CornerRadius(16);
            Padding = new Thickness(24, 14, 24, 14);
            HorizontalAlignment = HorizontalAlignment.Center;
            MaxWidth = 1100;
            var column = new StackPanel { Spacing = 10 };
            foreach (var t in new[] { line, changes })
            {
                t.TextWrapping = TextWrapping.Wrap;
                t.TextAlignment = TextAlignment.Center;
                t.MaxWidth = 1000;
            }
            column.Children.Add(line);
            column.Children.Add(changes);
            column.Children.Add(choices);
            Children.Add(column);
            Visibility = Visibility.Collapsed;
        }

        /// <summary>Shows the vote. The buttons are only rebuilt when a count, the pick or the choices change, so a focused one stays focused.</summary>
        public void Show(UpdateNotice update, string myVote, long nowSecs)
        {
            line.Text = UpdateVoteLogic.Line(update, nowSecs);
            var summary = update.Summary == null ? "" : string.Join(" \u00B7 ", update.Summary.Take(2));
            changes.Text = summary;
            changes.Visibility = summary.Length == 0 ? Visibility.Collapsed : Visibility.Visible;
            var picked = UpdateVoteLogic.Selected(update, myVote);
            var sig = (picked ?? "-") + "|" + string.Join(",", update.Choices.Select(c => c.Id + ":" + c.Votes + ":" + c.At));
            if (sig != signature)
            {
                var hadFocus = HasFocus();
                signature = sig;
                choices.Children.Clear();
                foreach (var c in update.Choices)
                {
                    var id = c.Id;
                    var b = Kit.Button(UpdateVoteLogic.ButtonText(c, picked == id));
                    b.Margin = new Thickness(0, 0, 10, 10);
                    b.HorizontalAlignment = HorizontalAlignment.Stretch;
                    b.Tag = id;
                    b.Click += (s, e) => { var h = ChoiceClicked; if (h != null) h(id); };
                    choices.Children.Add(b);
                }
                if (hadFocus) FocusFirst();
            }
            Visibility = Visibility.Visible;
        }

        public void Hide() { signature = ""; Visibility = Visibility.Collapsed; }

        public bool Votable { get { return Visibility == Visibility.Visible && choices.Children.Count > 0; } }

        /// <summary>The picked choice's button (or the first) takes the focus.</summary>
        public bool FocusFirst()
        {
            Button first = null;
            foreach (var child in choices.Children)
            {
                var b = child as Button;
                if (b == null) continue;
                if (first == null) first = b;
                if (b.Content is string && ((string)b.Content).StartsWith("\u2713")) { first = b; break; }
            }
            return first != null && first.Focus(FocusState.Programmatic);
        }

        public bool HasFocus()
        {
            var d = Windows.UI.Xaml.Input.FocusManager.GetFocusedElement() as DependencyObject;
            while (d != null)
            {
                if (ReferenceEquals(d, this)) return true;
                d = VisualTreeHelper.GetParent(d);
            }
            return false;
        }
    }

    /// <summary>The Up next card at the bottom right: what comes next, a countdown once the item is over, Play next and Dismiss.</summary>
    public sealed class NextUpCard : Grid
    {
        public event Action PlayClicked;
        public event Action DismissClicked;

        readonly TextBlock heading = Kit.Text("", 22, "AccentBrush", true);
        readonly TextBlock name = Kit.Text("", 28, "InkBrush", true);
        readonly TextBlock note = Kit.Text("", 22, "Ink2Brush");
        public Button PlayButton { get; private set; }
        public Button DismissButton { get; private set; }

        public NextUpCard()
        {
            Width = 560;
            HorizontalAlignment = HorizontalAlignment.Right;
            VerticalAlignment = VerticalAlignment.Bottom;
            Background = Ui.Brush(0xF2121319);
            BorderBrush = Kit.Brush("LineBrush");
            BorderThickness = new Thickness(1);
            CornerRadius = new CornerRadius(28);
            Padding = new Thickness(28);
            Visibility = Visibility.Collapsed;
            name.TextWrapping = TextWrapping.Wrap; name.MaxLines = 2;
            note.TextWrapping = TextWrapping.Wrap; note.MaxLines = 3;
            note.Visibility = Visibility.Collapsed;
            PlayButton = Kit.Primary("Next episode");
            PlayButton.MinHeight = 56; PlayButton.Padding = new Thickness(28, 0, 28, 0); PlayButton.FontSize = 24;
            PlayButton.Click += (s, e) => { var h = PlayClicked; if (h != null) h(); };
            DismissButton = Kit.Button("Dismiss");
            DismissButton.MinHeight = 56; DismissButton.Padding = new Thickness(28, 0, 28, 0); DismissButton.FontSize = 24;
            DismissButton.Click += (s, e) => { var h = DismissClicked; if (h != null) h(); };
            var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12, Margin = new Thickness(0, 8, 0, 0) };
            buttons.Children.Add(PlayButton);
            buttons.Children.Add(DismissButton);
            var stack = new StackPanel { Spacing = 10 };
            stack.Children.Add(heading);
            stack.Children.Add(name);
            stack.Children.Add(note);
            stack.Children.Add(buttons);
            Children.Add(stack);
        }

        /// <summary>Fills the card. <paramref name="next"/> may be null (a queue: only "Up next in queue" is known).</summary>
        public void Set(PlayItem next, int countdown, bool inQueue)
        {
            heading.Text = NextUpText.Heading(countdown, inQueue);
            name.Text = NextUpText.Name(next);
            name.Visibility = string.IsNullOrEmpty(name.Text) ? Visibility.Collapsed : Visibility.Visible;
            PlayButton.Content = NextUpText.PlayButton(inQueue);
        }
    }

    /// <summary>"Tachyon is restarting": the whole screen, calm. The screen carries on by itself when the server is back.</summary>
    public sealed class RestartingView : Grid
    {
        public event Action LeaveClicked;
        public Button LeaveButton { get; private set; }
        readonly TextBlock body = Kit.Text("", 26, "Ink2Brush");
        readonly TextBlock heading = Kit.Text(RestartText.Heading, 56, "InkBrush", true);

        public RestartingView()
        {
            // UWP has no radial gradient: a calm night gradient instead (Android uses a soft glow).
            var glow = new LinearGradientBrush { StartPoint = new Point(0.5, 0), EndPoint = new Point(0.5, 1) };
            glow.GradientStops.Add(new GradientStop { Color = Ui.Color(0xFF151A33), Offset = 0 });
            glow.GradientStops.Add(new GradientStop { Color = Ui.Color(0xFF07080D), Offset = 1 });
            Background = glow;
            Visibility = Visibility.Collapsed;

            var dot = new Windows.UI.Xaml.Shapes.Ellipse { Width = 20, Height = 20, Fill = Kit.Brush("AccentBrush"), HorizontalAlignment = HorizontalAlignment.Center };
            var pulse = new DoubleAnimation { From = 0.25, To = 1, Duration = new Duration(TimeSpan.FromMilliseconds(1400)), AutoReverse = true, RepeatBehavior = RepeatBehavior.Forever };
            Storyboard.SetTarget(pulse, dot);
            Storyboard.SetTargetProperty(pulse, "Opacity");
            var board = new Storyboard();
            board.Children.Add(pulse);
            Loaded += (s, e) => { if (Ui.Motion) board.Begin(); };
            Unloaded += (s, e) => board.Stop();

            body.TextWrapping = TextWrapping.Wrap;
            body.TextAlignment = TextAlignment.Center;
            body.TextTrimming = TextTrimming.None;
            body.MaxWidth = 900;
            heading.HorizontalAlignment = HorizontalAlignment.Center;
            LeaveButton = Kit.Button(RestartText.LeaveButton);
            LeaveButton.HorizontalAlignment = HorizontalAlignment.Center;
            LeaveButton.Click += (s, e) => { var h = LeaveClicked; if (h != null) h(); };
            var stack = new StackPanel { Spacing = 24, VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Center };
            stack.Children.Add(dot);
            stack.Children.Add(heading);
            stack.Children.Add(body);
            stack.Children.Add(LeaveButton);
            Children.Add(stack);
        }

        public void Show(long atMs, string title, bool slow = false)
        {
            heading.Text = slow ? RestartText.SlowHeading : RestartText.Heading;
            body.Text = slow ? RestartText.SlowBody(atMs, title) : RestartText.Body(atMs, title);
            Visibility = Visibility.Visible;
            LeaveButton.Focus(FocusState.Programmatic);
        }

        public void Hide() { Visibility = Visibility.Collapsed; }
    }

    /// <summary>"Can't play this": a plain sentence and Try again / Back.</summary>
    public sealed class PlayerStatusView : Grid
    {
        public event Action RetryClicked;
        public event Action BackClicked;
        public event Action OtherVersionClicked;
        public Button OtherVersionButton { get; private set; }
        public Button RetryButton { get; private set; }
        readonly TextBlock message = Kit.Text("", 26, "Ink2Brush");
        readonly TextBlock heading = Kit.Text("Can't play this", 44, "InkBrush", true);
        Button back;

        public PlayerStatusView()
        {
            Background = Ui.Brush(0xFF000000);
            Visibility = Visibility.Collapsed;
            heading.HorizontalAlignment = HorizontalAlignment.Center;
            message.TextWrapping = TextWrapping.Wrap;
            message.TextAlignment = TextAlignment.Center;
            message.TextTrimming = TextTrimming.None;
            message.MaxWidth = 1000;
            RetryButton = Kit.Primary("Try again");
            RetryButton.Click += (s, e) => { var h = RetryClicked; if (h != null) h(); };
            OtherVersionButton = Kit.Button("Try another version");
            OtherVersionButton.Visibility = Visibility.Collapsed;
            OtherVersionButton.Click += (s, e) => { var h = OtherVersionClicked; if (h != null) h(); };
            back = Kit.Button("Back");
            back.Click += (s, e) => { var h = BackClicked; if (h != null) h(); };
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, HorizontalAlignment = HorizontalAlignment.Center };
            row.Children.Add(RetryButton);
            row.Children.Add(OtherVersionButton);
            row.Children.Add(back);
            var stack = new StackPanel { Spacing = 24, VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Center };
            stack.Children.Add(heading);
            stack.Children.Add(message);
            stack.Children.Add(row);
            Children.Add(stack);
        }

        public void Show(string text) { Show(text, null); }

        /// <summary>
        /// Shows the sentence. With the server's error code it also picks the heading, and leaves out "Try again" when trying again
        /// cannot help (the stream was stopped by an admin, the title is gone): then the one button is Back, which goes to the title page.
        /// </summary>
        public void Show(string text, string code) { Show(text, code, false); }

        /// <summary>As above; <paramref name="otherVersion"/> adds "Try another version" (the title has a version that has not failed yet).</summary>
        public void Show(string text, string code, bool otherVersion)
        {
            message.Text = text ?? "";
            heading.Text = PlaybackErrors.Heading(code);
            var retry = PlaybackErrors.CanRetry(code);
            RetryButton.Visibility = retry ? Visibility.Visible : Visibility.Collapsed;
            OtherVersionButton.Visibility = retry && otherVersion ? Visibility.Visible : Visibility.Collapsed;
            Visibility = Visibility.Visible;
            (retry ? RetryButton : back).Focus(FocusState.Programmatic);
        }

        public void Hide() { Visibility = Visibility.Collapsed; }
    }
}
