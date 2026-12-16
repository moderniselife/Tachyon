// Small builders the player controls share (all UI is made in code, like TIcon and TDialog in App/Design).
// UNVERIFIED locally: UWP builds only in CI.
using System;
using Tachyon.XboxNative.Design;
using Windows.UI.Text;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Shapes;

namespace Tachyon.XboxNative.Player.Controls
{
    internal static class Kit
    {
        public static Brush Brush(string key) { return Ui.Resource<Brush>(key); }
        public static Style Style(string key) { return Ui.Resource<Style>(key); }

        public static TextBlock Text(string text, double size = 26, string brush = "InkBrush", bool bold = false)
        {
            var t = new TextBlock { Text = text ?? "", FontSize = size, Foreground = Brush(brush), TextTrimming = TextTrimming.CharacterEllipsis };
            if (bold) t.FontWeight = FontWeights.SemiBold;
            return t;
        }

        public static Button Button(object content, string style = "TButtonStyle")
        {
            return new Button { Content = content, Style = Style(style) };
        }

        /// <summary>The "Skip intro" style button: white, one per screen.</summary>
        public static Button Primary(string label)
        {
            return Button(label, "PrimaryButtonStyle");
        }
    }

    /// <summary>Solid shapes the design's icon set does not have (pause), on the same 24 grid.</summary>
    public static class PlayerGlyphs
    {
        public const string PlayPath = "M7 5l12 7-12 7z";
        public const string PausePath = "M7 5h3.5v14H7z M13.5 5H17v14h-3.5z";

        /// <summary>A solid icon of the given size in the given colour ("Play" or "Pause").</summary>
        public static UIElement Make(string name, Brush fill, double size)
        {
            var path = new Path
            {
                Data = (Geometry)Windows.UI.Xaml.Markup.XamlBindingHelper.ConvertValue(typeof(Geometry), name == "Pause" ? PausePath : PlayPath),
                Fill = fill,
            };
            var box = new Canvas { Width = 24, Height = 24 };
            box.Children.Add(path);
            return new Viewbox { Width = size, Height = size, Child = box, IsHitTestVisible = false };
        }
    }
}
