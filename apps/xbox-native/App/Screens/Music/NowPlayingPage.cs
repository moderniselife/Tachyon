using System;
using Tachyon.Core;
using Tachyon.Core.PlayerUi;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.MusicScreens
{
    /// <summary>
    /// Now Playing (NowPlayingScreen in Android's MusicScreens.kt): the cover, track, artist and album, a seek bar with the time,
    /// Previous, Pause or Play, Next and Stop, and the queue (press a track to jump to it). Back closes it; the music carries on.
    /// </summary>
    public sealed partial class NowPlayingPage : Page
    {
        readonly StackPanel body = new StackPanel { Spacing = 24, Padding = new Thickness(0, 24, 0, 120) };
        readonly RequestUi.FocusKeeper focus = new RequestUi.FocusKeeper();
        readonly Grid art = new Grid { Width = 320, Height = 320 };
        readonly TextBlock title = new TextBlock { Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), TextWrapping = TextWrapping.WrapWholeWords, MaxLines = 3 };
        readonly TextBlock by = new TextBlock { Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("Ink2Brush") };
        readonly Slider seek = new Slider { Minimum = 0, Maximum = 1, StepFrequency = 5000, IsThumbToolTipEnabled = false };
        readonly TextBlock elapsed = new TextBlock { Style = RequestUi.Res<Style>("MetaStyle") };
        readonly TextBlock total = new TextBlock { Style = RequestUi.Res<Style>("MetaStyle") };
        readonly TextBlock problem = new TextBlock { Style = RequestUi.Res<Style>("MetaStyle"), TextWrapping = TextWrapping.WrapWholeWords, Visibility = Visibility.Collapsed };
        readonly StackPanel queue = new StackPanel { Spacing = 8 };
        Button toggle;
        string builtFor;
        bool updating;
        bool focusedOnce;

        public NowPlayingPage()
        {
            NavigationCacheMode = NavigationCacheMode.Disabled;
            Content = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle"), Content = body };
            seek.ValueChanged += (s, e) => { if (!updating) MusicPlayer.Instance.SeekTo((long)e.NewValue); };
            Build();
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            MusicPlayer.Instance.Changed += Refresh;
            focusedOnce = false;
            builtFor = null;
            Refresh();
            if (!MusicPlayer.Instance.HasMedia) return;
            var idle = Dispatcher.RunIdleAsync(x => { if (!focusedOnce) focusedOnce = focus.Restore("toggle"); });
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e) => MusicPlayer.Instance.Changed -= Refresh;

        void Build()
        {
            var music = MusicPlayer.Instance;
            var head = new Grid { ColumnSpacing = 40, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            head.Children.Add(art);
            var text = new StackPanel { Spacing = 10, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(title);
            text.Children.Add(by);
            Grid.SetColumn(text, 1);
            head.Children.Add(text);
            body.Children.Add(head);

            var bar = new StackPanel { Spacing = 4, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            bar.Children.Add(seek);
            var times = new Grid();
            times.Children.Add(elapsed);
            total.HorizontalAlignment = HorizontalAlignment.Right;
            times.Children.Add(total);
            bar.Children.Add(times);
            body.Children.Add(bar);
            focus.Reg("seek", seek);

            var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            var previous = RequestUi.Pill("Previous", music.Previous, false);
            focus.Reg("previous", previous);
            toggle = RequestUi.Pill("Pause", music.Toggle);
            focus.Reg("toggle", toggle);
            var next = RequestUi.Pill("Next", music.Next, false);
            focus.Reg("next", next);
            var stop = RequestUi.Pill("Stop", music.Stop, false);   // Refresh sees the queue is gone and closes the page
            focus.Reg("stop", stop);
            var close = RequestUi.Pill("Close", () => ShellPage.Current?.GoBack(), false);
            focus.Reg("close", close);
            var addTo = RequestUi.Pill("Add to playlist", () => { var now = music.Current; if (now != null) MusicUi.AddToPlaylist(new[] { now.Id }); }, false);
            focus.Reg("addto", addTo);
            foreach (var b in new[] { previous, toggle, next, addTo, stop, close }) buttons.Children.Add(b);
            body.Children.Add(buttons);
            problem.Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0);
            body.Children.Add(problem);
            body.Children.Add(queue);
        }

        void Refresh()
        {
            var music = MusicPlayer.Instance;
            if (!music.HasMedia)
            {
                // the queue ended (or was stopped) while this page was up
                ShellPage.Current?.GoBack();
                return;
            }
            var now = music.Current;
            toggle.Content = music.IsPlaying ? "Pause" : "Play";
            title.Text = now.Title ?? "";
            by.Text = MusicLogic.NowLine(now);
            problem.Text = music.Problem ?? "";
            problem.Visibility = music.Problem == null ? Visibility.Collapsed : Visibility.Visible;
            var dur = Math.Max(1, music.DurationMs);
            updating = true;
            seek.Maximum = dur;
            seek.Value = Math.Min(music.PositionMs, dur);
            updating = false;
            elapsed.Text = PlayerClock.Format(music.PositionMs);
            total.Text = music.DurationMs > 0 ? PlayerClock.Format(music.DurationMs) : "";

            // the picture and the queue are rebuilt only when the track changes
            var signature = now.Id + "|" + music.Index;
            if (signature == builtFor) return;
            builtFor = signature;
            art.Children.Clear();
            art.Children.Add(MusicUi.Cover(LibraryScreens.CardItem.Media(now.Art, 480), null, now.Title, 320));
            BuildQueue(music);
        }

        void BuildQueue(MusicPlayer music)
        {
            queue.Children.Clear();
            if (music.Items.Count < 2) return;
            queue.Children.Add(RequestUi.Heading("Queue"));
            for (var i = 0; i < music.Items.Count; i++)
            {
                var index = i;
                var item = music.Items[i];
                var current = i == music.Index;
                var inner = new Grid { ColumnSpacing = 24, Padding = new Thickness(8, 4, 8, 4) };
                inner.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(72) });
                inner.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                inner.Children.Add(new TextBlock
                {
                    Text = (i + 1).ToString(System.Globalization.CultureInfo.InvariantCulture), Style = RequestUi.Res<Style>("MetaStyle"),
                    Foreground = RequestUi.Res<Brush>(current ? "AccentBrush" : "Ink2Brush"), VerticalAlignment = VerticalAlignment.Center,
                });
                var name = new TextBlock
                {
                    Text = item.Title, Style = RequestUi.Res<Style>("BodyStyle"), TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis,
                    Foreground = RequestUi.Res<Brush>(current ? "AccentBrush" : "InkBrush"),
                };
                Grid.SetColumn(name, 1);
                inner.Children.Add(name);
                var hit = new Button
                {
                    Style = RequestUi.Res<Style>("CardButtonStyle"), Content = inner, HorizontalAlignment = HorizontalAlignment.Stretch,
                    HorizontalContentAlignment = HorizontalAlignment.Stretch, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0),
                };
                hit.Click += (s, e) => music.SkipTo(index);
                Windows.UI.Xaml.Automation.AutomationProperties.SetName(hit, (current ? "Playing now, " : "") + item.Title);
                queue.Children.Add(hit);
            }
        }
    }
}
