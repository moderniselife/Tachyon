using System;
using Tachyon.Core.Design;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Controls.Primitives;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.Design
{
    /// <summary>Every design control on one page (debug builds): walk it with the D-pad and hold it next to Android TV.</summary>
    public sealed partial class GalleryPage : Page
    {
        public GalleryPage()
        {
            InitializeComponent();
            foreach (var hex in Palette.Accents)
            {
                var chip = new ToggleButton { Style = (Style)Application.Current.Resources["ChipStyle"], Content = hex, IsChecked = hex == Theme.Accent };
                var h = hex;
                chip.Click += (s, e) =>
                {
                    Theme.SetAccent(h);
                    foreach (ToggleButton other in AccentRow.Children) other.IsChecked = (string)other.Content == Theme.Accent;
                };
                AccentRow.Children.Add(chip);
            }
            foreach (var glyph in TIcon.Paths.Keys)
            {
                var cell = new StackPanel { Spacing = 12, Width = 120 };
                cell.Children.Add(new TIcon { Glyph = glyph, Size = 48, HorizontalAlignment = HorizontalAlignment.Center });
                cell.Children.Add(new TextBlock { Text = glyph, FontSize = 18, Foreground = (Windows.UI.Xaml.Media.Brush)Application.Current.Resources["Ink2Brush"], HorizontalAlignment = HorizontalAlignment.Center });
                IconRow.Children.Add(cell);
            }
            Loaded += (s, e) => (AccentRow.Children.Count > 0 ? AccentRow.Children[0] as Control : null)?.Focus(FocusState.Programmatic);
        }

        async void OnConfirm(object sender, RoutedEventArgs e)
        {
            var yes = await TDialog.ConfirmAsync("Remove from your list?", "You can add it back any time.", "Remove", "Keep it");
            Answer.Text = yes ? "You said remove." : "You kept it.";
        }

        async void OnPrompt(object sender, RoutedEventArgs e)
        {
            var code = await TDialog.PromptAsync("Join a watch party", "Type the code your friend gave you.", "Party code", "Join", "Cancel");
            Answer.Text = code == null ? "Cancelled." : "Code: " + code;
        }

        void OnShowError(object sender, RoutedEventArgs e)
        {
            ErrorHost.Visibility = Visibility.Visible;
            Error.Retry -= OnRetry;
            Error.Retry += OnRetry;
        }

        void OnRetry(object sender, EventArgs e)
        {
            ErrorHost.Visibility = Visibility.Collapsed;
            Answer.Text = "Tried again.";
        }

        void OnSeeAll(object sender, EventArgs e) => Answer.Text = "See all pressed.";

        void OnPlay(object sender, RoutedEventArgs e) => Answer.Text = "Play pressed.";

        /// <summary>Opens the player screen on a title id, to try the engine on a console.</summary>
        void OnPlayById(object sender, RoutedEventArgs e)
        {
            var id = PlayId.Text?.Trim();
            if (string.IsNullOrEmpty(id)) { Answer.Text = "Type a title id first."; return; }
            Shell.ShellPage.Current?.Go(Shell.RouteTable.Player, id);
        }
    }
}
