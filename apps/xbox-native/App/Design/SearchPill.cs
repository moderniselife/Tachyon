using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.Design
{
    /// <summary>
    /// The chip at the bottom-left of a search result: "Play" (the library has it), "+ Request" or "Requested"
    /// (SearchPillChip in Android's Categories.kt). As a label it goes in the poster's grid and ignores the pointer and the focus;
    /// <see cref="PosterCard"/> puts it in a button of its own when it can be pressed. The colours live here and only here: Play is a
    /// dark glass chip, Request and Requested a soft purple tint over a dark base so they stay readable on a white poster;
    /// white text, each with an edge.
    /// </summary>
    internal static class SearchPill
    {
        const uint PlayBackground = 0xC70E101Cu, PlayInk = 0xFFFFFFFFu, PlayEdge = 0x59FFFFFFu;
        const uint AskBackground = 0xE05A5EACu, AskInk = 0xFFFFFFFFu, AskEdge = 0xBFC8CCFFu;

        public static string Label(string pill, bool busy = false) =>
            busy ? "+ Requesting…" : pill == "play" ? "▶ Play" : pill == "requested" ? "✓ Requested" : "+ Request";

        /// <summary>The words said for a card: "in the library", "requested" or "not in the library, request it".</summary>
        public static string Spoken(string pill) => pill == "play" ? "in the library" : pill == "requested" ? "requested" : "not in the library, request it";

        /// <summary>The chip. <paramref name="inline"/>: no margin or placement, to sit inside a button.</summary>
        public static Border Make(string pill, bool inline = false, bool busy = false)
        {
            var play = pill == "play";
            var chip = new Border
            {
                CornerRadius = new CornerRadius(20),
                Padding = new Thickness(16, 4, 16, 5),
                BorderThickness = new Thickness(1.5),
                IsHitTestVisible = false,
                Background = Ui.Brush(play ? PlayBackground : AskBackground),
                BorderBrush = Ui.Brush(play ? PlayEdge : AskEdge),
                Child = new TextBlock
                {
                    Text = Label(pill, busy),
                    FontSize = 20,
                    FontWeight = Windows.UI.Text.FontWeights.Normal,
                    Foreground = Ui.Brush(play ? PlayInk : AskInk),
                },
            };
            if (!inline)
            {
                chip.HorizontalAlignment = HorizontalAlignment.Left;
                chip.VerticalAlignment = VerticalAlignment.Bottom;
                chip.Margin = new Thickness(16);
            }
            return chip;
        }
    }
}
