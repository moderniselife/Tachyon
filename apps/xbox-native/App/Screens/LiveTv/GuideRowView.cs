using System;
using System.Collections.Generic;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Windows.Foundation;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Automation;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Shapes;

namespace Tachyon.XboxNative.LiveScreens
{
    /// <summary>A grid that clips what it holds to its own bounds (the guide's rows slide their cells under it).</summary>
    internal sealed class ClipGrid : Grid
    {
        public ClipGrid()
        {
            SizeChanged += (s, e) => Clip = new RectangleGeometry { Rect = new Rect(0, 0, e.NewSize.Width, e.NewSize.Height) };
        }
    }

    /// <summary>
    /// One channel's row in the guide: the channel on the left (press A to watch it) and its programmes laid out by time.
    /// All rows slide together under the same window (<see cref="ApplyOffset"/>), so the channels stay put while time moves.
    /// </summary>
    public sealed class GuideRowView : Grid
    {
        public const double LabelWidth = 240;
        public const double RowHeight = 96;

        readonly Button label;
        readonly ClipGrid host = new ClipGrid();
        readonly Canvas canvas = new Canvas();
        readonly TranslateTransform shift = new TranslateTransform();
        readonly List<Button> cellButtons = new List<Button>();
        GuideView owner;

        public GuideRowView()
        {
            Height = RowHeight;
            ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(LabelWidth) });
            ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            label = new Button
            {
                Style = (Style)Application.Current.Resources["CardButtonStyle"],
                Width = LabelWidth - 12,
                Height = RowHeight - 8,
                HorizontalAlignment = HorizontalAlignment.Left,
                VerticalAlignment = VerticalAlignment.Center,
            };
            label.Click += (s, e) => { if (Channel != null) LiveFormat.Watch(Channel.Id); };
            Children.Add(label);
            SetColumn(host, 1);
            canvas.RenderTransform = shift;
            host.Children.Add(canvas);
            Children.Add(host);
            KeyDown += (s, e) => { if (owner != null) owner.OnRowKey(this, e); };
        }

        public Channel Channel { get; private set; }
        public Button Label { get { return label; } }
        public IReadOnlyList<Button> Cells { get { return cellButtons; } }

        public void Bind(GuideView owner, Channel channel, IReadOnlyList<GuideCell> cells, GuideLayout layout, long nowMs, double offset)
        {
            this.owner = owner;
            Channel = channel;
            AutomationProperties.SetName(label, LiveLogic.ChannelLabel(channel) + ", watch live");

            var number = new TextBlock { Text = channel.Number ?? "", FontSize = 22, FontWeight = Windows.UI.Text.FontWeights.Bold, Foreground = (Brush)Application.Current.Resources["AccentBrush"], VerticalAlignment = VerticalAlignment.Center };
            var name = new TextBlock { Text = channel.Name ?? "", FontSize = 22, Foreground = (Brush)Application.Current.Resources["InkBrush"], TextTrimming = TextTrimming.CharacterEllipsis, TextWrapping = TextWrapping.Wrap, MaxLines = 2, VerticalAlignment = VerticalAlignment.Center };
            var line = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 10, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(14, 0, 8, 0) };
            line.Children.Add(number);
            line.Children.Add(new Border { MaxWidth = LabelWidth - 100, Child = name });
            label.Content = new Border { Background = (Brush)Application.Current.Resources["SurfaceBrush"], CornerRadius = new CornerRadius(16), Child = line };

            canvas.Children.Clear();
            cellButtons.Clear();
            canvas.Width = layout.TotalWidth;
            canvas.Height = RowHeight;
            var now = layout.NowX(nowMs);
            foreach (var cell in cells)
            {
                var b = MakeCell(cell, nowMs);
                Canvas.SetLeft(b, cell.X);
                Canvas.SetTop(b, 4);
                canvas.Children.Add(b);
                cellButtons.Add(b);
            }
            if (now.HasValue)
            {
                var line2 = new Rectangle { Width = 3, Height = RowHeight, Fill = (Brush)Application.Current.Resources["AccentBrush"], IsHitTestVisible = false };
                Canvas.SetLeft(line2, now.Value - 1);
                canvas.Children.Add(line2);
            }
            ApplyOffset(offset);
        }

        Button MakeCell(GuideCell cell, long nowMs)
        {
            var p = cell.Programme;
            var airing = LiveTime.Airing(p, nowMs);
            var title = new TextBlock
            {
                Text = (p.RecordingId != null ? "REC  " : "") + p.Title,
                FontSize = 24,
                FontWeight = Windows.UI.Text.FontWeights.Medium,
                Foreground = (Brush)Application.Current.Resources["InkBrush"],
                TextTrimming = TextTrimming.CharacterEllipsis,
                MaxLines = 1,
            };
            var time = new TextBlock { Text = LiveFormat.Span(p), FontSize = 20, Foreground = (Brush)Application.Current.Resources["Ink3Brush"], TextTrimming = TextTrimming.CharacterEllipsis, MaxLines = 1 };
            var panel = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Spacing = 2 };
            panel.Children.Add(title);
            panel.Children.Add(time);
            var box = new Border
            {
                Background = (Brush)Application.Current.Resources[airing ? "AccentFaintBrush" : "SurfaceBrush"],
                CornerRadius = new CornerRadius(14),
                Padding = new Thickness(16, 6, 16, 6),
                Child = panel,
            };
            var b = new Button
            {
                Style = (Style)Application.Current.Resources["CardButtonStyle"],
                Content = box,
                Width = cell.Width,
                Height = RowHeight - 8,
                Tag = cell,
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
                VerticalContentAlignment = VerticalAlignment.Stretch,
            };
            FocusLift.SetGrow(b, 1.04);
            AutomationProperties.SetName(b, p.Title + ", " + LiveFormat.Span(p));
            b.Click += (s, e) => { if (owner != null) owner.OnCellClick(Channel, ((GuideCell)((Button)s).Tag).Programme); };
            b.GotFocus += (s, e) => { if (owner != null) owner.EnsureVisible(((GuideCell)((Button)s).Tag)); };
            return b;
        }

        public void ApplyOffset(double offset) { shift.X = -offset; }

        /// <summary>The cell showing at this x (in the grid's own width), or the nearest one after it, or the last one.</summary>
        public Button CellAt(double x)
        {
            Button best = null;
            foreach (var b in cellButtons)
            {
                var c = (GuideCell)b.Tag;
                if (x >= c.X && x < c.X + c.Width + GuideLayout.Gap) return b;
                if (c.X >= x) return best == null || ((GuideCell)best.Tag).X < x ? b : best;
                best = b;
            }
            return best;
        }
    }
}
