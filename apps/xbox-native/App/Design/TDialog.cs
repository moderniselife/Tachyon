using System;
using System.Threading.Tasks;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.Design
{
    /// <summary>
    /// Frosted sheets (docs/design.md: 28 px corners on a TV) for questions: a confirmation and a
    /// one-line text prompt. They work with the D-pad (B closes), the keyboard (Esc closes) and the mouse.
    /// Only one is open at a time; asking while one is open answers "no".
    /// </summary>
    public static class TDialog
    {
        static bool open;

        public static async Task<bool> ConfirmAsync(string title, string message, string yes = "OK", string no = "Cancel")
        {
            var text = new TextBlock { Text = message, TextWrapping = TextWrapping.WrapWholeWords, FontSize = 24, MaxWidth = 720, Foreground = Ui.Resource<Brush>("Ink2Brush") };
            return await Show(title, text, yes, no, ContentDialogButton.None) == ContentDialogResult.Primary;
        }

        /// <summary>Asks for one line of text. Null when cancelled.</summary>
        public static async Task<string> PromptAsync(string title, string message, string placeholder, string ok = "OK", string cancel = "Cancel")
        {
            var box = new TextBox { PlaceholderText = placeholder, FontSize = 28, MinHeight = 64, MaxWidth = 720, AcceptsReturn = false };
            var panel = new StackPanel { Spacing = 24 };
            panel.Children.Add(new TextBlock { Text = message, TextWrapping = TextWrapping.WrapWholeWords, FontSize = 24, MaxWidth = 720, Foreground = Ui.Resource<Brush>("Ink2Brush") });
            panel.Children.Add(box);
            var result = await Show(title, panel, ok, cancel);
            return result == ContentDialogResult.Primary ? box.Text.Trim() : null;
        }

        static async Task<ContentDialogResult> Show(string title, UIElement content, string primary, string close, ContentDialogButton main = ContentDialogButton.Primary)
        {
            if (open) return ContentDialogResult.None;
            open = true;
            try
            {
                var dialog = new ContentDialog
                {
                    Title = title,
                    Content = content,
                    PrimaryButtonText = primary,
                    CloseButtonText = close ?? "",   // empty: no second button
                    DefaultButton = main,   // a default button gets the system accent look, so only the text prompt has one (Enter sends it)
                    Background = Ui.Brush(0xF5121319),
                    Foreground = Ui.Resource<Brush>("InkBrush"),
                    FontFamily = Ui.Resource<FontFamily>("GeistFont"),
                    CornerRadius = new CornerRadius(28),
                    PrimaryButtonStyle = Ui.Resource<Style>("PrimaryButtonStyle"),
                    CloseButtonStyle = Ui.Resource<Style>("TButtonStyle"),
                };
                return await dialog.ShowAsync();
            }
            finally
            {
                open = false;
            }
        }
    }
}
