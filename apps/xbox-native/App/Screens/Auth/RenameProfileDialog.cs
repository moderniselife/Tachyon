using System;
using System.Threading.Tasks;
using Tachyon.Core;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.SignIn
{
    /// <summary>Edit profile: a name box in a dialog. Only the profile's name changes, not how the account signs in.</summary>
    static class RenameProfileDialog
    {
        /// <summary>The new name, or null when it was cancelled or left as it was.</summary>
        public static async Task<string> AskAsync(Profile profile)
        {
            var name = new TextBox { Text = profile.Name, MaxLength = 40, FontSize = 22 };
            var panel = new StackPanel { Spacing = 10, MinWidth = 520 };
            panel.Children.Add(new TextBlock { Text = "Only the profile's name changes, not how you sign in.", TextWrapping = TextWrapping.Wrap, Opacity = 0.7, FontSize = 16 });
            panel.Children.Add(name);
            var dialog = new ContentDialog { Title = "Edit profile", Content = panel, PrimaryButtonText = "Save", CloseButtonText = "Cancel", IsPrimaryButtonEnabled = false, DefaultButton = ContentDialogButton.Primary };
            name.TextChanged += (s, e) => dialog.IsPrimaryButtonEnabled = !string.IsNullOrWhiteSpace(name.Text) && name.Text.Trim() != profile.Name;
            return await dialog.ShowAsync() == ContentDialogResult.Primary ? name.Text.Trim() : null;
        }
    }
}
