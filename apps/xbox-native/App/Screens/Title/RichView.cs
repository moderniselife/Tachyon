using System;
using System.Collections.Generic;
using System.Linq;
using Tachyon.Core;
using Windows.System;
using Windows.UI.Text;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Documents;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.Titles
{
    /// <summary>
    /// A description drawn from the server's blocks (paragraphs, headings, lists, quotes, bold, italic, links), or the plain
    /// text when there are none (older servers). Built from controls and runs, never from markup. Links can't be reached
    /// by the gamepad inside text, so they come as buttons under it; only http(s) addresses open, in the system browser.
    /// </summary>
    internal static class RichView
    {
        public static FrameworkElement Build(IList<RichBlock> blocks, string fallback, double size, double lineHeight, int maxBlocks = int.MaxValue, int maxLines = 0)
        {
            if (blocks == null || blocks.Count == 0)
            {
                var plain = Parts.Text(fallback, size, Parts.Ink2, lineHeight: lineHeight, maxLines: maxLines);
                plain.HorizontalAlignment = HorizontalAlignment.Left;
                return plain;
            }
            var column = new StackPanel { Spacing = size * 0.5, HorizontalAlignment = HorizontalAlignment.Left };
            var shown = blocks.Take(maxBlocks).ToList();
            foreach (var b in shown)
            {
                switch (b.Type)
                {
                    case "heading":
                        column.Children.Add(Block(b.Spans, size + (b.Level <= 1 ? 8 : b.Level == 2 ? 5 : 3), lineHeight + 6, maxLines, Parts.Ink, bold: true, italic: false));
                        break;
                    case "quote":
                        var quote = new Border { BorderBrush = Parts.Accent, BorderThickness = new Thickness(4, 0, 0, 0), Padding = new Thickness(18, 0, 0, 0) };
                        quote.Child = Block(b.Spans, size, lineHeight, maxLines, Parts.Ink2, bold: false, italic: true);
                        column.Children.Add(quote);
                        break;
                    case "list":
                        var list = new StackPanel { Spacing = size * 0.25 };
                        for (var i = 0; i < b.Items.Count; i++)
                        {
                            var row = new Grid();
                            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(size * 1.6) });
                            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                            var mark = Parts.Text(b.Ordered ? (b.Start + i) + "." : "•", size, Parts.Ink2, lineHeight: lineHeight);
                            var item = Block(b.Items[i], size, lineHeight, maxLines, Parts.Ink2, bold: false, italic: false);
                            Grid.SetColumn(item, 1);
                            row.Children.Add(mark);
                            row.Children.Add(item);
                            list.Children.Add(row);
                        }
                        column.Children.Add(list);
                        break;
                    default:
                        column.Children.Add(Block(b.Spans, size, lineHeight, maxLines, Parts.Ink2, bold: false, italic: false));
                        break;
                }
            }
            var links = RichText.Links(shown, 3);
            if (links.Count > 0)
            {
                var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
                foreach (var link in links)
                {
                    var url = link.Key;
                    row.Children.Add(Parts.Secondary("Open " + RichText.Host(url), async (s, e) =>
                    {
                        var safe = RichText.SafeLink(url);
                        if (safe == null) return;
                        try { await Launcher.LaunchUriAsync(new Uri(safe)); }
                        catch (Exception) { /* no browser here: nothing to open */ }
                    }, "link"));
                }
                column.Children.Add(row);
            }
            return column;
        }

        /// <summary>One paragraph, heading, quote line or list item as a RichTextBlock of runs.</summary>
        static RichTextBlock Block(IList<RichSpan> spans, double size, double lineHeight, int maxLines, Brush color, bool bold, bool italic)
        {
            var text = new RichTextBlock
            {
                FontSize = size, LineHeight = lineHeight, Foreground = color, TextWrapping = TextWrapping.WrapWholeWords,
                IsTextSelectionEnabled = false, HorizontalAlignment = HorizontalAlignment.Left,
            };
            if (maxLines > 0) { text.MaxLines = maxLines; text.TextTrimming = TextTrimming.CharacterEllipsis; }
            var paragraph = new Paragraph();
            foreach (var s in spans ?? new List<RichSpan>())
            {
                if (string.IsNullOrEmpty(s.Text)) continue;
                var parts = s.Text.Split('\n');
                for (var i = 0; i < parts.Length; i++)
                {
                    if (i > 0) paragraph.Inlines.Add(new LineBreak());
                    if (parts[i].Length == 0) continue;
                    var run = new Run { Text = parts[i] };
                    if (bold || s.Bold) run.FontWeight = FontWeights.Bold;
                    if (italic || s.Italic) run.FontStyle = FontStyle.Italic;
                    if (RichText.SafeLink(s.Href) != null) { run.Foreground = Parts.Accent; run.TextDecorations = TextDecorations.Underline; }
                    paragraph.Inlines.Add(run);
                }
            }
            text.Blocks.Add(paragraph);
            return text;
        }
    }
}
