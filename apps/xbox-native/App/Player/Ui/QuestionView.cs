// A full-screen question or message over the player with one or two buttons: "Are you still watching?" and the
// sleep timer's "Sleep timer ended. Playback paused.". UNVERIFIED locally: UWP builds only in CI.
using System;
using Tachyon.XboxNative.Design;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.Player.Controls
{
    public sealed class PlayerQuestionView : Grid
    {
        public event Action FirstClicked;
        public event Action SecondClicked;
        readonly TextBlock heading = Kit.Text("", 44, "InkBrush", true);
        readonly TextBlock message = Kit.Text("", 26, "Ink2Brush");
        readonly Button first = Kit.Primary("");
        readonly Button second = Kit.Button("");

        public PlayerQuestionView()
        {
            Background = Ui.Brush(0xE6000000);
            Visibility = Visibility.Collapsed;
            heading.HorizontalAlignment = HorizontalAlignment.Center;
            heading.TextWrapping = TextWrapping.Wrap;
            heading.TextAlignment = TextAlignment.Center;
            message.TextWrapping = TextWrapping.Wrap;
            message.TextAlignment = TextAlignment.Center;
            message.TextTrimming = TextTrimming.None;
            message.MaxWidth = 1000;
            first.Click += (s, e) => { var h = FirstClicked; if (h != null) h(); };
            second.Click += (s, e) => { var h = SecondClicked; if (h != null) h(); };
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, HorizontalAlignment = HorizontalAlignment.Center };
            row.Children.Add(first);
            row.Children.Add(second);
            var stack = new StackPanel { Spacing = 24, VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Center };
            stack.Children.Add(heading);
            stack.Children.Add(message);
            stack.Children.Add(row);
            Children.Add(stack);
        }

        /// <summary>Shows it; the first button (when there is one) has the focus. <paramref name="firstText"/> null: only the second button.</summary>
        public void Show(string title, string body, string firstText, string secondText)
        {
            heading.Text = title ?? "";
            message.Text = body ?? "";
            message.Visibility = string.IsNullOrEmpty(body) ? Visibility.Collapsed : Visibility.Visible;
            first.Content = firstText ?? "";
            first.Visibility = firstText == null ? Visibility.Collapsed : Visibility.Visible;
            second.Content = secondText;
            Visibility = Visibility.Visible;
            (firstText == null ? second : first).Focus(FocusState.Programmatic);
        }

        public void SetBody(string body) { message.Text = body ?? ""; }
        public void Hide() { Visibility = Visibility.Collapsed; }
    }
}
