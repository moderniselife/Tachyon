using System;
using System.Collections.Generic;
using System.Collections.Specialized;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Windows.Foundation;
using Windows.System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.LiveScreens
{
    /// <summary>
    /// Live TV's guide grid (GuideTab in Android's LiveScreens.kt): channels down the left, six hours of programmes across,
    /// a line at "now". Rows load a page at a time. The window slides under fixed channel names: Left and Right move from
    /// programme to programme (the grid follows the focus), Up and Down keep the time you are at. A on a channel watches it,
    /// A on a programme opens its details with Watch.
    /// </summary>
    public sealed partial class GuideView : UserControl
    {
        const double EdgeMargin = 32;

        readonly HashSet<GuideRowView> rows = new HashSet<GuideRowView>();
        readonly Canvas ticks = new Canvas();
        readonly TranslateTransform ticksShift = new TranslateTransform();
        LiveGuideVm vm;
        double offset;
        bool scrolledToNow;
        DateTime lastLoad = DateTime.MinValue;

        public GuideView()
        {
            InitializeComponent();
            ticks.RenderTransform = ticksShift;
            TickHost.Children.Add(ticks);
            TickHost.SizeChanged += (s, e) => TickHost.Clip = new RectangleGeometry { Rect = new Rect(0, 0, e.NewSize.Width, e.NewSize.Height) };
            Problem.Retry += (s, e) => { var _ = vm.RefreshAsync(); };
        }

        /// <summary>Starts loading (once). Coming back after a while loads it afresh, so the window is around the time it is now.</summary>
        public void Start(ApiClient api)
        {
            if (vm == null)
            {
                vm = new LiveGuideVm(api);
                RowList.ItemsSource = vm.Channels;
                vm.Channels.CollectionChanged += OnChannels;
                vm.PropertyChanged += OnVm;
                Render();
            }
            else if (DateTime.UtcNow - lastLoad < TimeSpan.FromMinutes(5)) return;
            lastLoad = DateTime.UtcNow;
            var _ = vm.RefreshAsync();
        }

        public bool FocusFirst()
        {
            if (vm == null || vm.Channels.Count == 0) return EarlierButton.Focus(FocusState.Programmatic);
            var row = RowAt(0);
            var target = row == null ? null : (row.CellAt(offset + 1) ?? row.Label);
            return target != null ? target.Focus(FocusState.Programmatic) : EarlierButton.Focus(FocusState.Programmatic);
        }

        // ---- what is loaded ----

        void OnChannels(object sender, NotifyCollectionChangedEventArgs e)
        {
            if (e.Action == NotifyCollectionChangedAction.Reset)
            {
                scrolledToNow = false;
            }
            if (e.Action == NotifyCollectionChangedAction.Add && !scrolledToNow)
            {
                scrolledToNow = true;
                BuildTicks();
                GoToNow();
                var idle = Dispatcher.RunIdleAsync(a => FocusFirst());
            }
            Render();
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        void Render()
        {
            if (vm == null) return;
            Busy.Visibility = vm.Loading ? Visibility.Visible : Visibility.Collapsed;
            if (vm.Error != null) { Problem.Message = vm.Error; Problem.Visibility = Visibility.Visible; }
            else Problem.Visibility = Visibility.Collapsed;
            Empty.Visibility = vm.IsEmpty ? Visibility.Visible : Visibility.Collapsed;
        }

        void OnContainerContentChanging(ListViewBase sender, ContainerContentChangingEventArgs args)
        {
            if (args.InRecycleQueue || vm == null) return;
            var row = args.ItemContainer.ContentTemplateRoot as GuideRowView;
            var channel = args.Item as Channel;
            if (row == null || channel == null) return;
            rows.Add(row);
            row.Bind(this, channel, vm.CellsFor(channel.Id), vm.Layout, Now(), offset);
            if (vm.NeedsMore(args.ItemIndex)) { var _ = vm.LoadMoreAsync(); }
        }

        static long Now() { return DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(); }

        // ---- the time window ----

        double ViewportWidth { get { return TickHost.ActualWidth > 0 ? TickHost.ActualWidth : 1400; } }

        void BuildTicks()
        {
            ticks.Children.Clear();
            var layout = vm.Layout;
            ticks.Width = layout.TotalWidth;
            foreach (var t in layout.Ticks())
            {
                var text = new TextBlock { Text = LiveFormat.Clock(t.Key), FontSize = 22, Foreground = (Brush)Application.Current.Resources["Ink2Brush"] };
                Canvas.SetLeft(text, t.Value + 8);
                Canvas.SetTop(text, 2);
                ticks.Children.Add(text);
            }
        }

        void SetOffset(double value)
        {
            var max = Math.Max(0, vm.Layout.TotalWidth - ViewportWidth);
            value = Math.Max(0, Math.Min(max, value));
            if (Math.Abs(value - offset) < 0.5) return;
            offset = value;
            ticksShift.X = -offset;
            foreach (var r in rows) r.ApplyOffset(offset);
        }

        void GoToNow()
        {
            var x = vm.Layout.NowX(Now());
            SetOffset((x ?? 0) - 40);
        }

        /// <summary>A programme got focus: slide the window just enough to show all (or the start) of it.</summary>
        internal void EnsureVisible(GuideCell cell)
        {
            if (vm == null) return;
            var left = cell.X;
            var right = cell.X + cell.Width;
            var width = ViewportWidth;
            if (left < offset) SetOffset(left - EdgeMargin);
            else if (right > offset + width) SetOffset(Math.Min(right - width + EdgeMargin, left - EdgeMargin));
        }

        void OnEarlier(object sender, RoutedEventArgs e) { if (vm != null) SetOffset(offset - ViewportWidth * 0.8); }
        void OnLater(object sender, RoutedEventArgs e) { if (vm != null) SetOffset(offset + ViewportWidth * 0.8); }
        void OnNow(object sender, RoutedEventArgs e) { if (vm != null) GoToNow(); }

        // ---- a programme ----

        internal async void OnCellClick(Channel channel, Programme p)
        {
            try
            {
                var now = Now();
                var airing = LiveTime.Airing(p, now);
                var lines = new List<string>();
                var s = LiveTime.Parse(p.Start);
                var en = LiveTime.Parse(p.Stop);
                lines.Add(LiveLogic.ChannelLabel(channel) + (s.HasValue ? "   " + LiveFormat.DayClock(s.Value) : "") + (en.HasValue ? " - " + LiveFormat.Clock(en.Value) : ""));
                var ep = string.Join("  ", new[] { p.EpisodeNum, p.Subtitle }.Where(x => !string.IsNullOrWhiteSpace(x)));
                if (ep.Length > 0) lines.Add(ep);
                if (!string.IsNullOrWhiteSpace(p.Description))
                    lines.Add(p.Description.Length > 400 ? p.Description.Substring(0, 400) + "…" : p.Description);
                var watch = await TDialog.ConfirmAsync(p.Title, string.Join("\n\n", lines), airing ? "Watch live" : "Watch channel", "Close");
                if (watch) LiveFormat.Watch(channel.Id);
            }
            catch (Exception) { /* a dialog that could not open just does nothing */ }
        }

        // ---- moving around with the D-pad ----

        static void Direction(VirtualKey k, out int dx, out int dy)
        {
            dx = 0; dy = 0;
            if (k == VirtualKey.Left || k == VirtualKey.GamepadDPadLeft || k == VirtualKey.GamepadLeftThumbstickLeft) dx = -1;
            else if (k == VirtualKey.Right || k == VirtualKey.GamepadDPadRight || k == VirtualKey.GamepadLeftThumbstickRight) dx = 1;
            else if (k == VirtualKey.Up || k == VirtualKey.GamepadDPadUp || k == VirtualKey.GamepadLeftThumbstickUp) dy = -1;
            else if (k == VirtualKey.Down || k == VirtualKey.GamepadDPadDown || k == VirtualKey.GamepadLeftThumbstickDown) dy = 1;
        }

        internal void OnRowKey(GuideRowView row, KeyRoutedEventArgs e)
        {
            int dx, dy;
            Direction(e.Key, out dx, out dy);
            var source = e.OriginalSource as Button;
            if ((dx == 0 && dy == 0) || source == null || vm == null) return;
            var onLabel = ReferenceEquals(source, row.Label);

            if (dx != 0)
            {
                if (onLabel)
                {
                    if (dx < 0) return; // leaving the grid on the left: nothing to do here
                    var first = row.CellAt(offset + 1);
                    if (first != null) { first.Focus(FocusState.Keyboard); e.Handled = true; }
                    return;
                }
                var cells = row.Cells;
                var i = -1;
                for (var n = 0; n < cells.Count; n++) if (ReferenceEquals(cells[n], source)) { i = n; break; }
                var j = i + dx;
                if (j < 0) row.Label.Focus(FocusState.Keyboard);
                else if (j < cells.Count) cells[j].Focus(FocusState.Keyboard);
                e.Handled = true; // the end of a row stays where it is
                return;
            }

            var index = vm.Channels.IndexOf(row.Channel);
            var target = index + dy;
            if (index < 0 || target < 0 || target >= vm.Channels.Count) return; // above the first row: the tabs take it
            double? anchor = onLabel ? (double?)null : Math.Max(((GuideCell)source.Tag).X, offset) + 1;
            if (!TryFocusRow(target, anchor))
            {
                // the row is not on screen yet: bring it in, then focus it
                RowList.ScrollIntoView(vm.Channels[target]);
                var idle = Dispatcher.RunIdleAsync(a => TryFocusRow(target, anchor));
            }
            e.Handled = true;
        }

        GuideRowView RowAt(int index)
        {
            var item = RowList.ContainerFromIndex(index) as ListViewItem;
            return item == null ? null : item.ContentTemplateRoot as GuideRowView;
        }

        bool TryFocusRow(int index, double? anchor)
        {
            var row = RowAt(index);
            if (row == null) return false;
            var target = anchor.HasValue ? (row.CellAt(anchor.Value) ?? row.Label) : row.Label;
            return target.Focus(FocusState.Keyboard);
        }
    }
}
