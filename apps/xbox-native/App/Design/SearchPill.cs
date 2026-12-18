using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.Design
{
    /// <summary>
    /// The quiet glass chip at the bottom-left of a search result: "Play" (the library has it), "+ Request" or "Requested"
    /// (SearchPillChip in Android's Categories.kt). Put it in the poster's grid; it ignores the pointer and the focus.
    /// </summary>
    internal static class SearchPill
    {
        public static string Label(string pill) => pill == "play" ? "▶ Play" : pill == "requested" ? "✓ Requested" : "+ Request";

        /// <summary>The words said for a card: "in the library", "requested" or "not in the library, request it".</summary>
        public static string Spoken(string pill) => pill == "play" ? "in the library" : pill == "requested" ? "requested" : "not in the library, request it";

        public static Border Make(string pill)
        {
            var play = pill == "play";
            return new Border
            {
                HorizontalAlignment = HorizontalAlignment.Left,
                VerticalAlignment = VerticalAlignment.Bottom,
                Margin = new Thickness(16),
                CornerRadius = new CornerRadius(20),
                Padding = new Thickness(16, 4, 16, 5),
                BorderThickness = new Thickness(1),
                IsHitTestVisible = false,
                Background = Ui.Brush(play ? 0x9E0E101Cu : 0x997B83F0u),
                BorderBrush = Ui.Brush(play ? 0x59FFFFFFu : 0xBFC8CCFFu),
                Child = new TextBlock
                {
                    Text = Label(pill),
                    FontSize = 20,
                    FontWeight = Windows.UI.Text.FontWeights.Normal,
                    Foreground = Ui.Brush(0xFFFFFFFFu),
                },
            };
        }
    }
}
