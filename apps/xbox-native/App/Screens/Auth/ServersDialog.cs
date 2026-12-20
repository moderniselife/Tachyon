using System;
using System.Threading.Tasks;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Services;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.SignIn
{
    /// <summary>
    /// "Switch server": the servers this console knows. Each keeps its own sign-in, so picking one needs no new login.
    /// Every row is a button, so the controller reaches all of them. True when the server in use changed (the app
    /// goes back through the sign-in route to open it).
    /// </summary>
    static class ServersDialog
    {
        public static async Task<bool> RunAsync()
        {
            var changed = false;
            while (true)
            {
                var store = AppSession.Store;
                var current = store.Current.ServerUrl;
                var panel = new StackPanel { Spacing = 10 };
                ContentDialog dialog = null;
                string removeUrl = null;
                Button Row(string url, string note, bool active)
                {
                    var text = new StackPanel();
                    text.Children.Add(new TextBlock { Text = Label(url), FontSize = 22, FontWeight = Windows.UI.Text.FontWeights.SemiBold });
                    text.Children.Add(new TextBlock { Text = note, FontSize = 16, Opacity = 0.7 });
                    var b = new Button { Content = text, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Left, Padding = new Thickness(16, 10, 16, 10) };
                    b.Click += (s, e) =>
                    {
                        if (!active) { store.SwitchServer(url); changed = true; }
                        dialog.Hide();
                    };
                    return b;
                }
                if (!string.IsNullOrEmpty(current))
                    AddRow(panel, Row(current, store.Current.Token != null ? "In use, signed in" : "In use, not signed in", true), current, u => { removeUrl = u; dialog.Hide(); });
                foreach (var s in store.OtherServers)
                    AddRow(panel, Row(s.Url, s.SignedIn ? "Signed in" : "Not signed in", false), s.Url, u => { removeUrl = u; dialog.Hide(); });
                dialog = new ContentDialog { Title = "Servers", Content = new ScrollViewer { Content = panel, MaxHeight = 520 }, PrimaryButtonText = "Add a server", CloseButtonText = "Close" };
                var result = await dialog.ShowAsync();
                if (removeUrl != null)
                {
                    var ok = await TDialog.ConfirmAsync("Remove " + Label(removeUrl) + "?", "You are signed out of that server only. The others keep their sign-ins.", "Remove", "Keep it");
                    if (ok) { var wasCurrent = removeUrl == current; store.RemoveServer(removeUrl); if (wasCurrent) return true; }
                    continue;
                }
                if (result == ContentDialogResult.Primary) { store.AddServer(); return true; }
                return changed;
            }
        }

        static void AddRow(StackPanel panel, Button pick, string url, Action<string> remove)
        {
            var row = new Grid { ColumnSpacing = 10 };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var del = new Button { Content = "Remove", VerticalAlignment = VerticalAlignment.Stretch };
            del.Click += (s, e) => remove(url);
            Grid.SetColumn(del, 1);
            row.Children.Add(pick);
            row.Children.Add(del);
            panel.Children.Add(row);
        }

        public static string Label(string url) => (url ?? "").Replace("https://", "").Replace("http://", "").TrimEnd('/');
    }
}
