// The scrub bar: position, chapter ticks, a knob, and a thumbnail from the trickplay sheets above it while aiming.
// Gamepad / keyboard: Left and Right (while it has focus) aim a seek in 10 s steps (30 s after a run), and the jump is
// made when the presses stop; A / Enter jumps at once. Mouse and touch: click or drag on the bar.
// Ported from apps/android .../ui/PlayerScreen.kt (Scrubber, TrickThumb). UNVERIFIED locally: UWP builds only in CI.
using System;
using System.Collections.Generic;
using Tachyon.Core.Playback;
using Tachyon.Core.PlayerUi;
using Tachyon.XboxNative.Design;
using Windows.Foundation;
using Windows.System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Media.Imaging;
using Windows.UI.Xaml.Shapes;

namespace Tachyon.XboxNative.Player.Controls
{
    public sealed class PlayerScrubber : UserControl
    {
        const double PreviewWidth = 280;

        public event Action<long> SeekRequested;

        /// <summary>Thumbnails (null for none). Give <see cref="SheetUrl"/> too.</summary>
        public TrickplayManifest Trickplay { get; set; }
        /// <summary>The absolute address (with token) of a trickplay sheet.</summary>
        public Func<int, string> SheetUrl { get; set; }

        IList<Chapter> chapters = new List<Chapter>();
        public IList<Chapter> Chapters
        {
            get { return chapters; }
            set { chapters = value ?? new List<Chapter>(); LayoutTicks(); }
        }

        readonly ScrubModel scrub = new ScrubModel();
        readonly Grid root = new Grid { Height = 48, Background = Ui.Brush(0x00000000) };
        readonly Border track = new Border { Height = 6, CornerRadius = new CornerRadius(5), Background = Kit.Brush("TrackBrush"), VerticalAlignment = VerticalAlignment.Center };
        readonly Border fill = new Border { Height = 6, CornerRadius = new CornerRadius(5), Background = Kit.Brush("AccentBrush"), HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Center };
        readonly Canvas ticks = new Canvas { IsHitTestVisible = false };
        readonly Ellipse knob = new Ellipse { Width = 20, Height = 20, Fill = Kit.Brush("InkBrush"), HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Center, RenderTransform = new TranslateTransform() };
        readonly Canvas overlay = new Canvas { IsHitTestVisible = false };
        readonly Border preview = new Border { Visibility = Visibility.Collapsed, Width = PreviewWidth, IsHitTestVisible = false };
        readonly Grid thumbHost = new Grid { Background = Ui.Brush(0xFF111111) };
        readonly Image thumb = new Image { Stretch = Stretch.None, HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Top, RenderTransformOrigin = new Point(0, 0) };
        readonly TextBlock previewText = Kit.Text("", 22, "InkBrush", true);
        readonly Dictionary<int, BitmapImage> sheets = new Dictionary<int, BitmapImage>();
        readonly DispatcherTimer timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(100) };
        readonly System.Diagnostics.Stopwatch clock = System.Diagnostics.Stopwatch.StartNew();

        long position, duration;
        long? hoverMs;
        bool dragging;

        public PlayerScrubber()
        {
            IsTabStop = true;
            UseSystemFocusVisuals = false;
            HorizontalContentAlignment = HorizontalAlignment.Stretch;
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(this, "Seek bar");

            root.Children.Add(track);
            root.Children.Add(fill);
            root.Children.Add(ticks);
            root.Children.Add(knob);
            thumbHost.Width = PreviewWidth;
            thumbHost.Children.Add(thumb);
            var stack = new StackPanel { Spacing = 6, HorizontalAlignment = HorizontalAlignment.Center };
            stack.Children.Add(thumbHost);
            previewText.TextAlignment = TextAlignment.Center;
            previewText.TextWrapping = TextWrapping.Wrap;
            previewText.MaxWidth = PreviewWidth + 80;
            var labelBox = new Border { Background = Ui.Brush(0xCC000000), CornerRadius = new CornerRadius(8), Padding = new Thickness(10, 3, 10, 3), HorizontalAlignment = HorizontalAlignment.Center, Child = previewText };
            stack.Children.Add(labelBox);
            preview.Child = stack;
            overlay.Children.Add(preview);
            root.Children.Add(overlay);
            Content = root;

            root.SizeChanged += (s, e) => { thumbHost.Clip = null; LayoutTicks(); Refresh(); };
            GotFocus += (s, e) => Refresh();
            LostFocus += (s, e) => { if (scrub.Pending.HasValue) CommitNow(); Refresh(); };
            KeyDown += OnKeyDown;
            root.PointerPressed += OnPointerPressed;
            root.PointerMoved += OnPointerMoved;
            root.PointerReleased += OnPointerReleased;
            root.PointerCaptureLost += (s, e) => { if (dragging) { dragging = false; CommitNow(); } };
            root.PointerExited += (s, e) => { if (!dragging) { hoverMs = null; Refresh(); } };
            timer.Tick += (s, e) => { if (scrub.ShouldCommit(clock.ElapsedMilliseconds)) CommitNow(); };
            Loaded += (s, e) => timer.Start();
            Unloaded += (s, e) => timer.Stop();
        }

        /// <summary>The real position and length (called about 4 times a second).</summary>
        public void SetPosition(long positionMs, long durationMs)
        {
            position = positionMs;
            if (durationMs != duration) { duration = durationMs; LayoutTicks(); }
            Refresh();
        }

        public bool IsAiming { get { return scrub.Pending.HasValue; } }

        void CommitNow()
        {
            var to = scrub.Commit();
            if (to.HasValue)
            {
                position = to.Value;
                var h = SeekRequested;
                if (h != null) h(to.Value);
            }
            Refresh();
        }

        // ---- keys ----

        static int Direction(VirtualKey k)
        {
            if (k == VirtualKey.Left || k == VirtualKey.GamepadDPadLeft || k == VirtualKey.GamepadLeftThumbstickLeft) return -1;
            if (k == VirtualKey.Right || k == VirtualKey.GamepadDPadRight || k == VirtualKey.GamepadLeftThumbstickRight) return 1;
            return 0;
        }

        void OnKeyDown(object sender, KeyRoutedEventArgs e)
        {
            var dir = Direction(e.Key);
            if (dir != 0 && duration > 0)
            {
                scrub.Nudge(dir, position, duration, clock.ElapsedMilliseconds);
                e.Handled = true;
                Refresh();
            }
            else if ((e.Key == VirtualKey.Enter || e.Key == VirtualKey.GamepadA) && scrub.Pending.HasValue)
            {
                e.Handled = true;
                CommitNow();
            }
        }

        // ---- pointer ----

        double FractionAt(PointerRoutedEventArgs e)
        {
            var w = root.ActualWidth;
            return w <= 0 ? 0 : Math.Max(0, Math.Min(1, e.GetCurrentPoint(root).Position.X / w));
        }

        void OnPointerPressed(object sender, PointerRoutedEventArgs e)
        {
            if (duration <= 0) return;
            Focus(FocusState.Pointer);
            dragging = true;
            root.CapturePointer(e.Pointer);
            scrub.AimAt(ScrubModel.FromFraction(FractionAt(e), duration), long.MaxValue / 4); // commits on release, not on a timer
            e.Handled = true;
            Refresh();
        }

        void OnPointerMoved(object sender, PointerRoutedEventArgs e)
        {
            if (duration <= 0) return;
            var ms = ScrubModel.FromFraction(FractionAt(e), duration);
            if (dragging) scrub.AimAt(ms, long.MaxValue / 4);
            else hoverMs = ms;
            Refresh();
        }

        void OnPointerReleased(object sender, PointerRoutedEventArgs e)
        {
            if (!dragging) return;
            dragging = false;
            root.ReleasePointerCapture(e.Pointer);
            CommitNow();
            e.Handled = true;
        }

        // ---- drawing ----

        void Refresh()
        {
            var w = root.ActualWidth;
            var frac = scrub.Fraction(position, duration);
            var focused = FocusState != FocusState.Unfocused;
            var h = focused || scrub.Pending.HasValue ? 12.0 : 6.0;
            track.Height = h; fill.Height = h;
            var k = focused || scrub.Pending.HasValue ? 30.0 : 20.0;
            knob.Width = k; knob.Height = k;
            fill.Width = Math.Max(0, w * frac);
            ((TranslateTransform)knob.RenderTransform).X = w * frac - k / 2;

            var ms = scrub.Pending ?? hoverMs;
            if (!ms.HasValue || duration <= 0) { preview.Visibility = Visibility.Collapsed; return; }
            var f = PlaybackLogic.Fraction(ms.Value, duration);
            var m = Trickplay;
            var tile = TrickplayLogic.Tile(m, ms.Value);
            double ph = 0;
            if (m != null && tile.HasValue && m.TileWidth > 0 && SheetUrl != null)
            {
                var scale = PreviewWidth / m.TileWidth;
                ph = m.TileHeight * scale;
                thumbHost.Height = ph;
                thumbHost.Visibility = Visibility.Visible;
                thumbHost.Clip = new RectangleGeometry { Rect = new Rect(0, 0, PreviewWidth, ph) };
                var t = tile.Value;
                thumb.Source = Sheet(t.Sheet);
                var group = new TransformGroup();
                group.Children.Add(new TranslateTransform { X = -t.X, Y = -t.Y });
                group.Children.Add(new ScaleTransform { ScaleX = scale, ScaleY = scale });
                thumb.RenderTransform = group;
            }
            else thumbHost.Visibility = Visibility.Collapsed;
            var chapter = ChapterLogic.LabelAt(chapters, ms.Value);
            previewText.Text = chapter == null ? PlayerClock.Format(ms.Value) : chapter + " · " + PlayerClock.Format(ms.Value);
            preview.Visibility = Visibility.Visible;
            var x = Math.Max(0, Math.Min(w - PreviewWidth, w * f - PreviewWidth / 2));
            Canvas.SetLeft(preview, x);
            Canvas.SetTop(preview, -(ph + 76));
        }

        BitmapImage Sheet(int index)
        {
            BitmapImage img;
            if (sheets.TryGetValue(index, out img)) return img;
            var url = SheetUrl(index);
            Uri uri;
            if (string.IsNullOrEmpty(url) || !Uri.TryCreate(url, UriKind.Absolute, out uri)) return null;
            img = new BitmapImage(uri);
            sheets[index] = img;
            return img;
        }

        void LayoutTicks()
        {
            ticks.Children.Clear();
            var w = root.ActualWidth;
            if (w <= 0) return;
            foreach (var t in ChapterLogic.Ticks(chapters, duration))
            {
                var r = new Rectangle { Width = 3, Height = 20, Fill = Ui.Brush(0xCC000000) };
                Canvas.SetLeft(r, w * t - 1);
                Canvas.SetTop(r, 14);
                ticks.Children.Add(r);
            }
        }

        /// <summary>Call after Chapters or the duration changed.</summary>
        public void RelayoutTicks() { LayoutTicks(); }
    }
}
