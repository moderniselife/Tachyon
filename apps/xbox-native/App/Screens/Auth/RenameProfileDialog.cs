using System;
using System.Linq;
using System.Threading.Tasks;
using Tachyon.Core;
using Windows.UI;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.SignIn
{
    /// <summary>Edit profile: name, colour and icon in a dialog. Only the profile changes, not how the account signs in.</summary>
    static class RenameProfileDialog
    {
        /// <summary>What changed (null fields stay as they were), or null when it was cancelled or nothing changed.</summary>
        public static async Task<ProfileEdit> AskAsync(Profile profile)
        {
            var color = profile.Color ?? "";
            var icon = profile.Icon ?? "";
            var name = new TextBox { Text = profile.Name, MaxLength = 40, FontSize = 22 };
            var panel = new StackPanel { Spacing = 10, MinWidth = 520 };
            panel.Children.Add(new TextBlock { Text = "Only the profile changes, not how you sign in.", TextWrapping = TextWrapping.Wrap, Opacity = 0.7, FontSize = 16 });
            panel.Children.Add(name);
            var preview = new Design.Avatar { Diameter = 64, HorizontalAlignment = HorizontalAlignment.Left };
            panel.Children.Add(preview);
            ContentDialog dialog = null;
            Action refresh = () =>
            {
                preview.Profile = name.Text; preview.ColorHex = color; preview.Icon = icon;
                dialog.IsPrimaryButtonEnabled = !string.IsNullOrWhiteSpace(name.Text)
                    && (name.Text.Trim() != profile.Name || color != (profile.Color ?? "") || icon != (profile.Icon ?? ""));
            };

            panel.Children.Add(new TextBlock { Text = "Colour", FontSize = 18, FontWeight = Windows.UI.Text.FontWeights.SemiBold });
            var colors = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            foreach (var c in ProfileLook.Colors)
            {
                var hex = c;
                uint argb; Tachyon.Core.Design.Palette.TryParse(hex, out argb);
                var b = new Button { Width = 48, Height = 48, MinWidth = 48, Padding = new Thickness(0), CornerRadius = new CornerRadius(24), Background = new SolidColorBrush(Color.FromArgb((byte)(argb >> 24), (byte)(argb >> 16), (byte)(argb >> 8), (byte)argb)) };
                Windows.UI.Xaml.Automation.AutomationProperties.SetName(b, "Colour " + hex);
                b.Content = new TextBlock { Text = "\u2713", FontSize = 22, Foreground = new SolidColorBrush(Colors.Black), Visibility = hex == color ? Visibility.Visible : Visibility.Collapsed };
                b.Click += (s, e) =>
                {
                    color = hex;
                    foreach (Button o in colors.Children) ((TextBlock)o.Content).Visibility = o == b ? Visibility.Visible : Visibility.Collapsed;
                    refresh();
                };
                colors.Children.Add(b);
            }
            panel.Children.Add(colors);

            panel.Children.Add(new TextBlock { Text = "Icon", FontSize = 18, FontWeight = Windows.UI.Text.FontWeights.SemiBold });
            var icons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            var options = new[] { new System.Collections.Generic.KeyValuePair<string, string>("", "First letter of the name") }.Concat(ProfileLook.Icons);
            foreach (var o in options)
            {
                var value = o.Key;
                var b = new Button { Width = 48, Height = 48, MinWidth = 48, Padding = new Thickness(0), FontSize = 22, Content = value.Length == 0 ? "A" : value };
                Windows.UI.Xaml.Automation.AutomationProperties.SetName(b, o.Value);
                b.Opacity = value == icon ? 1 : 0.6;
                b.Click += (s, e) =>
                {
                    icon = value;
                    foreach (Button x in icons.Children) x.Opacity = ReferenceEquals(x, b) ? 1 : 0.6;
                    refresh();
                };
                icons.Children.Add(b);
            }
            panel.Children.Add(icons);

            dialog = new ContentDialog { Title = "Edit profile", Content = panel, PrimaryButtonText = "Save", CloseButtonText = "Cancel", IsPrimaryButtonEnabled = false, DefaultButton = ContentDialogButton.Primary };
            name.TextChanged += (s, e) => refresh();
            refresh();
            if (await dialog.ShowAsync() != ContentDialogResult.Primary) return null;
            var trimmed = name.Text.Trim();
            return new ProfileEdit
            {
                Name = trimmed != profile.Name ? trimmed : null,
                Color = color != (profile.Color ?? "") ? color : null,
                Icon = icon != (profile.Icon ?? "") ? icon : null,
            };
        }
    }
}
