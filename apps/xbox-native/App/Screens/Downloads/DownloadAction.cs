using System;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Shell;
using Windows.UI.Core;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.DownloadScreens
{
    /// <summary>
    /// The Download button of a film or episode page (DownloadAction in Android's DownloadsScreen.kt): "Download" asks for a quality, then it
    /// shows how far the download is and "Downloaded" once it is on the device; pressing it then opens Downloads. It follows the download
    /// store by itself, so a page needs only to add the button.
    /// </summary>
    internal static class DownloadAction
    {
        /// <summary>The round icon button of the title page's row.</summary>
        public static Button Icon(string titleId, string key, long? durationMs, long? originalBytes, string fileId) =>
            Make(titleId, key, false, durationMs, originalBytes, fileId);

        /// <summary>The small pill of an episode's row.</summary>
        public static Button Pill(string titleId, string key, long? durationMs, long? originalBytes, string fileId) =>
            Make(titleId, key, true, durationMs, originalBytes, fileId);

        static Button Make(string titleId, string key, bool pill, long? durationMs, long? originalBytes, string fileId)
        {
            var b = new Button { Style = RequestUi.Res<Style>(pill ? "TButtonStyle" : "IconButtonStyle"), Tag = key };
            if (pill) { b.FontSize = 24; b.MinHeight = 52; b.Padding = new Thickness(24, 0, 24, 0); }
            var store = OfflineHost.Controller.Store;
            Action refresh = () => Apply(b, pill, store.ForTitle(titleId));
            Action changed = () => { var _ = b.Dispatcher.RunAsync(CoreDispatcherPriority.Normal, () => refresh()); };
            b.Loaded += (s, e) => { store.Changed -= changed; store.Changed += changed; refresh(); };
            b.Unloaded += (s, e) => store.Changed -= changed;
            refresh();
            b.Click += async (s, e) =>
            {
                if (store.ForTitle(titleId) != null) { ShellPage.Current.Go(RouteTable.Downloads); return; }
                var quality = await DownloadDialog.PickAsync(durationMs, originalBytes);
                if (quality == null) return;
                var problem = await OfflineHost.Controller.RequestAsync(titleId, quality, fileId, durationMs, null, originalBytes);
                if (problem != null) await TDialog.ConfirmAsync("Couldn't start the download", problem, "OK", "Close");
            };
            return b;
        }

        static void Apply(Button b, bool pill, OfflineItem item)
        {
            var label = item == null ? "Download" : item.Done ? "Downloaded" : DownloadLogic.Status(item);
            var accent = item != null ? RequestUi.Res<Brush>("AccentBrush") : RequestUi.Res<Brush>("InkBrush");
            if (pill)
            {
                b.Content = label;
                b.Foreground = item != null ? accent : RequestUi.Res<Brush>("Ink2Brush");
            }
            else
            {
                b.Content = new TIcon { Glyph = item != null && item.Done ? "Check" : "Download", Size = 30 };
                b.Foreground = accent;
                Windows.UI.Xaml.Automation.AutomationProperties.SetName(b, label);
            }
        }
    }

    /// <summary>"Download quality": Original, High, Medium or Low with a guess at the size (DownloadDialog in Android's DownloadsScreen.kt).</summary>
    internal static class DownloadDialog
    {
        static bool open;

        /// <summary>The chosen quality id ("original", "high"...), or null when cancelled.</summary>
        public static async Task<string> PickAsync(long? durationMs, long? originalBytes)
        {
            if (open) return null;
            open = true;
            try
            {
                string picked = null;
                var dialog = new ContentDialog
                {
                    Title = "Download quality",
                    CloseButtonText = "Cancel",
                    DefaultButton = ContentDialogButton.None,
                    Background = Ui.Brush(0xF5121319),
                    Foreground = RequestUi.Res<Brush>("InkBrush"),
                    FontFamily = RequestUi.Res<FontFamily>("GeistFont"),
                    CornerRadius = new CornerRadius(28),
                    CloseButtonStyle = RequestUi.Res<Style>("TButtonStyle"),
                };
                var panel = new StackPanel { Spacing = 12, MinWidth = 640 };
                Button first = null;
                foreach (var r in DownloadLogic.Rungs)
                {
                    var rung = r;
                    var est = DownloadLogic.EstimateBytes(rung.Id, durationMs, originalBytes);
                    var words = new StackPanel { Spacing = 2 };
                    words.Children.Add(new TextBlock { Text = rung.Label + (est.HasValue ? "  ·  ~" + DownloadLogic.Size(est.Value) : ""), FontSize = 28, FontWeight = Windows.UI.Text.FontWeights.SemiBold });
                    words.Children.Add(new TextBlock { Text = rung.Hint, Style = RequestUi.Res<Style>("MetaStyle") });
                    var button = new Button { Style = RequestUi.Res<Style>("TButtonStyle"), Content = words, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Left };
                    button.Click += (s, e) => { picked = rung.Id; dialog.Hide(); };
                    panel.Children.Add(button);
                    if (first == null || rung.Id == "high") first = button;
                }
                dialog.Content = panel;
                dialog.Opened += (s, e) => { if (first != null) first.Focus(FocusState.Programmatic); };
                await dialog.ShowAsync();
                return picked;
            }
            catch (Exception) { return null; }
            finally { open = false; }
        }
    }
}
