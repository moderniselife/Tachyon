using System.Collections.Generic;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Data;
using Windows.UI.Xaml.Markup;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Shapes;

namespace Tachyon.XboxNative.Design
{
    /// <summary>
    /// The line icons (TIcons.kt: 24 box, 1.9 stroke, round caps), the same on every platform.
    /// Use it as &lt;design:TIcon Glyph="Home" Size="30" /&gt;. The colour is the control's Foreground
    /// (which it inherits). Names are in <see cref="Paths"/>.
    /// </summary>
    public sealed class TIcon : UserControl
    {
        /// <summary>SVG path data on a 24 x 24 grid. Play, More and the names ending in "Filled" are solid shapes.</summary>
        public static readonly Dictionary<string, string> Paths = new Dictionary<string, string>
        {
            { "Home", "M4 11l8-7 8 7v9h-5v-6H9v6H4z" },
            { "Live", "M5 6h14a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2z M8 2l4 4 4-4" },
            { "Hot", "M12 3c1 4 5 5 5 10a5 5 0 0 1-10 0c0-3 2-4 2-6 1 1 2 2 3 2 0-2-1-4 0-6z" },
            { "Mine", "M12 4a4 4 0 1 1 0 8a4 4 0 1 1 0-8z M4 21c1-4 4-6 8-6s7 2 8 6" },
            { "Search", "M11 4a7 7 0 1 1 0 14a7 7 0 1 1 0-14z M20 20l-4-4" },
            { "Chevron", "M9 6l6 6-6 6" },
            { "Down", "M6 9l6 6 6-6" },
            { "Download", "M12 4v11M7.5 11l4.5 4.5 4.5-4.5M5 20h14" },
            { "Settings", "M12 9a3 3 0 1 1 0 6a3 3 0 1 1 0-6z M12 2v3M12 19v3M2 12h3M19 12h3M5 5l2 2M17 17l2 2M5 19l2-2M17 7l2-2" },
            { "Play", "M7 5l12 7-12 7z" },
            { "Plus", "M12 5v14M5 12h14" },
            { "Check", "M5 12.5l4.5 4.5L19 7.5" },
            { "Info", "M12 3a9 9 0 1 1 0 18a9 9 0 1 1 0-18zM12 11v6M12 7.5v.5" },
            { "Bell", "M6 17V11a6 6 0 1 1 12 0v6l1.5 2h-15z M10 21h4" },
            // the title page's round buttons (TIcon in Components.kt), on the same grid
            { "Heart", "M12 19.68C2.88 13.44 2.4 7.68 6.72 5.76C9.6 4.32 11.52 6.24 12 7.68C12.48 6.24 14.4 4.32 17.28 5.76C21.6 7.68 21.12 13.44 12 19.68z" },
            { "HeartFilled", "M12 19.68C2.88 13.44 2.4 7.68 6.72 5.76C9.6 4.32 11.52 6.24 12 7.68C12.48 6.24 14.4 4.32 17.28 5.76C21.6 7.68 21.12 13.44 12 19.68z" },
            { "ThumbDown", "M16.32 4.8L8.64 4.8C7.2 4.8 6.48 5.76 6.24 6.72L4.8 12.96C4.56 14.4 5.52 15.36 6.96 15.36L10.56 15.36L9.84 18.24C9.6 19.68 11.28 20.64 12.24 19.68L16.32 14.4z M18.24 4.8L18.24 14.4" },
            { "ThumbDownFilled", "M16.32 4.8L8.64 4.8C7.2 4.8 6.48 5.76 6.24 6.72L4.8 12.96C4.56 14.4 5.52 15.36 6.96 15.36L10.56 15.36L9.84 18.24C9.6 19.68 11.28 20.64 12.24 19.68L16.32 14.4z M18.24 4.8L18.24 14.4" },
            { "More", "M4.2 12a1.8 1.8 0 1 0 3.6 0a1.8 1.8 0 1 0-3.6 0z M10.2 12a1.8 1.8 0 1 0 3.6 0a1.8 1.8 0 1 0-3.6 0z M16.2 12a1.8 1.8 0 1 0 3.6 0a1.8 1.8 0 1 0-3.6 0z" },
        };

        static readonly HashSet<string> Solid = new HashSet<string> { "Play", "More", "HeartFilled", "ThumbDownFilled" };

        public static readonly DependencyProperty GlyphProperty =
            DependencyProperty.Register(nameof(Glyph), typeof(string), typeof(TIcon), new PropertyMetadata(null, (d, e) => ((TIcon)d).Rebuild()));
        public static readonly DependencyProperty SizeProperty =
            DependencyProperty.Register(nameof(Size), typeof(double), typeof(TIcon), new PropertyMetadata(24.0, (d, e) => ((TIcon)d).Rebuild()));

        public string Glyph { get => (string)GetValue(GlyphProperty); set => SetValue(GlyphProperty, value); }
        public double Size { get => (double)GetValue(SizeProperty); set => SetValue(SizeProperty, value); }

        public TIcon()
        {
            IsTabStop = false;
            IsHitTestVisible = false;
            Loaded += (s, e) => Rebuild();
        }

        void Rebuild()
        {
            if (Glyph == null || !Paths.TryGetValue(Glyph, out var data)) { Content = null; return; }
            var solid = Solid.Contains(Glyph);
            var path = new Path
            {
                Data = (Geometry)XamlBindingHelper.ConvertValue(typeof(Geometry), data),
                StrokeThickness = solid ? 0 : 1.9,
                StrokeStartLineCap = PenLineCap.Round,
                StrokeEndLineCap = PenLineCap.Round,
                StrokeLineJoin = PenLineJoin.Round,
            };
            // The colour is whatever Foreground this icon inherits, so a button can recolour it.
            var binding = new Binding { Source = this, Path = new PropertyPath(nameof(Foreground)) };
            path.SetBinding(solid ? Shape.FillProperty : Shape.StrokeProperty, binding);
            var box = new Canvas { Width = 24, Height = 24 };
            box.Children.Add(path);
            Content = new Viewbox { Width = Size, Height = Size, Child = box };
            HideFromReaders();
        }

        void HideFromReaders() =>
            Windows.UI.Xaml.Automation.AutomationProperties.SetAccessibilityView(this, Windows.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
    }
}
