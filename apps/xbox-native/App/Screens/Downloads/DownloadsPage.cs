using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.Core.Design;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Player;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Shell;
using Windows.UI.Core;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.DownloadScreens
{
    /// <summary>
    /// Downloads (DownloadsScreen in Android's DownloadsScreen.kt): the download manager and the offline library in one list. Everything
    /// on it comes from the device's own store, so it opens and plays with no network. Each row has the title, how far it is, and
    /// Play (once it is on the device), Retry (a failed one) and Remove or Cancel (after a question).
    /// </summary>
    public sealed partial class DownloadsPage : Page
    {
        sealed class Row
        {
            public string Signature;
            public TextBlock Status;
            public TProgressBar Bar;
            public TextBlock Meta;
        }

        readonly StackPanel body = new StackPanel { Spacing = 16, Padding = new Thickness(0, 0, 0, 120) };
        readonly TextBlock summary = new TextBlock { Style = RequestUi.Res<Style>("MetaStyle"), Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
        readonly TextBlock error = new TextBlock { Style = RequestUi.Res<Style>("MetaStyle"), Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0), Visibility = Visibility.Collapsed };
        readonly StackPanel list = new StackPanel { Spacing = 16 };
        readonly RequestUi.FocusKeeper focus = new RequestUi.FocusKeeper();
        readonly Dictionary<string, Row> rows = new Dictionary<string, Row>();
        DownloadsVm vm;
        string structure;
        bool queued;

        public DownloadsPage()
        {
            NavigationCacheMode = NavigationCacheMode.Disabled;
            var title = new TextBlock
            {
                Text = "Downloads", Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"),
                Margin = new Thickness(RequestUi.Gutter, 24, RequestUi.Gutter, 0),
            };
            error.Foreground = new SolidColorBrush(Windows.UI.Color.FromArgb(255, 255, 138, 128));
            body.Children.Add(summary);
            body.Children.Add(error);
            body.Children.Add(list);

            var scroll = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle"), Content = body };
            var root = new Grid();
            root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
            root.Children.Add(title);
            Grid.SetRow(scroll, 1);
            root.Children.Add(scroll);
            Content = root;
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            Detach();
            var controller = OfflineHost.Controller;
            vm = new DownloadsVm(controller) { Online = OfflineHost.Online };
            vm.PropertyChanged += OnVm;
            structure = null;
            Render();
            OfflineHost.EnsureStarted();
            var idle = Dispatcher.RunIdleAsync(a => focus.FocusFirst());
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e) => Detach();

        void Detach()
        {
            if (vm == null) return;
            vm.PropertyChanged -= OnVm;
            vm.Dispose();
            vm = null;
        }

        // the store changes on background threads, often while a copy runs: draw at most a few times a second
        void OnVm(object sender, PropertyChangedEventArgs e)
        {
            if (queued) return;
            queued = true;
            var _ = Dispatcher.RunAsync(CoreDispatcherPriority.Normal, async () =>
            {
                await System.Threading.Tasks.Task.Delay(250);
                queued = false;
                if (vm != null) Render();
            });
        }

        void Render()
        {
            summary.Text = vm.Summary;
            summary.Visibility = string.IsNullOrEmpty(vm.Summary) ? Visibility.Collapsed : Visibility.Visible;
            error.Text = vm.Error ?? "";
            error.Visibility = string.IsNullOrEmpty(vm.Error) ? Visibility.Collapsed : Visibility.Visible;

            // A new, finished or removed download (or a changed state) redraws the list; a percentage only moves its own bar.
            var sig = string.Join("|", vm.Items.Select(i => i.JobId + ":" + i.Phase + ":" + i.Played));
            if (sig != structure)
            {
                structure = sig;
                Rebuild();
                return;
            }
            foreach (var i in vm.Items)
            {
                if (!rows.TryGetValue(i.JobId, out var row)) continue;
                row.Status.Text = DownloadLogic.Status(i);
                row.Meta.Text = DownloadsVm.Meta(i);
                if (row.Bar != null) row.Bar.Value = i.Progress;
            }
        }

        void Rebuild()
        {
            var keep = focus.Current();
            focus.Clear();
            rows.Clear();
            list.Children.Clear();
            if (vm.Items.Count == 0)
            {
                list.Children.Add(RequestUi.Note(vm.EmptyText));
                return;
            }
            foreach (var item in vm.Items) list.Children.Add(BuildRow(item));
            if (keep != null) { var idle = Dispatcher.RunIdleAsync(a => { if (!focus.Restore(keep)) focus.FocusFirst(); }); }
        }

        FrameworkElement BuildRow(OfflineItem i)
        {
            var row = new Row { Signature = i.JobId };
            rows[i.JobId] = row;

            // a plain tile in the artwork's colours (pictures can't be fetched with no network), with where the viewer is
            var tile = new Grid { Width = 96, Height = 144, Background = Hex(i.Bg, 0xFF1A1E2A) };
            tile.Children.Add(new TextBlock
            {
                Text = (i.Title ?? "").Length == 0 ? "" : i.Title.Substring(0, 1).ToUpperInvariant(), FontSize = 44, FontWeight = Windows.UI.Text.FontWeights.Bold,
                Foreground = Hex(i.Ink, 0xFFF2F4F8), HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center,
            });
            var watched = DownloadsVm.Watched(i);
            if (watched > 0) tile.Children.Add(new TProgressBar { Value = watched, VerticalAlignment = VerticalAlignment.Bottom });
            RoundedClip.Apply(tile, 12);

            var text = new StackPanel { Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(new TextBlock
            {
                Text = i.Title, Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), TextWrapping = TextWrapping.NoWrap,
                TextTrimming = TextTrimming.CharacterEllipsis,
            });
            if (!string.IsNullOrWhiteSpace(i.Subtitle))
                text.Children.Add(new TextBlock { Text = i.Subtitle, Style = RequestUi.Res<Style>("MetaStyle"), TextTrimming = TextTrimming.CharacterEllipsis, TextWrapping = TextWrapping.NoWrap });
            row.Meta = new TextBlock { Text = DownloadsVm.Meta(i), Style = RequestUi.Res<Style>("MetaStyle") };
            text.Children.Add(row.Meta);
            row.Status = new TextBlock
            {
                Text = DownloadLogic.Status(i), Style = RequestUi.Res<Style>("MetaStyle"),
                Foreground = i.Failed ? new SolidColorBrush(Windows.UI.Color.FromArgb(255, 255, 138, 128)) : i.Done ? RequestUi.Res<Brush>("AccentBrush") : RequestUi.Res<Brush>("Ink2Brush"),
            };
            text.Children.Add(row.Status);
            if (!i.Done && !i.Failed)
            {
                row.Bar = new TProgressBar { Value = i.Progress, MaxWidth = 720, HorizontalAlignment = HorizontalAlignment.Left };
                text.Children.Add(row.Bar);
            }

            var buttons = new StackPanel { Spacing = 12, VerticalAlignment = VerticalAlignment.Center };
            var id = i.JobId;
            if (i.Done)
            {
                var play = RequestUi.Pill("Play", () => ShellPage.Current.Go(RouteTable.Player, new PlayerArgs { OfflineJobId = id }));
                focus.Reg("play:" + id, play);
                buttons.Children.Add(play);
            }
            if (i.Failed)
            {
                var retry = RequestUi.Pill("Retry", () => vm.Retry(id), false);
                focus.Reg("retry:" + id, retry);
                buttons.Children.Add(retry);
            }
            var remove = RequestUi.Pill(i.Done ? "Remove" : "Cancel", () => { var _ = ConfirmAsync(i); }, false);
            focus.Reg("remove:" + id, remove);
            buttons.Children.Add(remove);

            var grid = new Grid { ColumnSpacing = 24, Padding = new Thickness(24) };
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            grid.Children.Add(tile);
            Grid.SetColumn(text, 1);
            grid.Children.Add(text);
            Grid.SetColumn(buttons, 2);
            grid.Children.Add(buttons);

            var panel = new GlassPanel { CornerRadius = new CornerRadius(24), Content = grid, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            return panel;
        }

        async System.Threading.Tasks.Task ConfirmAsync(OfflineItem i)
        {
            var yes = await TDialog.ConfirmAsync(DownloadsVm.ConfirmTitle(i), DownloadsVm.Describe(i), DownloadsVm.ConfirmAction(i), "Keep");
            if (yes && vm != null) vm.Remove(i.JobId);
        }

        static Brush Hex(string hex, uint fallback)
        {
            uint argb;
            if (!Palette.TryParse(hex, out argb)) argb = fallback;
            return new SolidColorBrush(Windows.UI.Color.FromArgb(0xFF, (byte)(argb >> 16), (byte)(argb >> 8), (byte)argb));
        }
    }
}
