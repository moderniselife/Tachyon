using System;
using System.Collections.Generic;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Services;
using Windows.System;
using Windows.UI.Text;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Controls.Primitives;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Shapes;

namespace Tachyon.XboxNative.Titles
{
    /// <summary>
    /// Pieces both title pages share, drawn at the Android TV sizes (Android dp times two on a 1080p screen):
    /// text, the round buttons, small pills, a season or episode with its Request button, About, Cast and Crew,
    /// More like this. Everything here is built in code so the two pages can rebuild a section when its data changes.
    /// </summary>
    internal static class Parts
    {
        public static Brush Ink => Ui.Resource<Brush>("InkBrush");
        public static Brush Ink2 => Ui.Resource<Brush>("Ink2Brush");
        public static Brush Ink3 => Ui.Resource<Brush>("Ink3Brush");
        public static Brush Accent => Ui.Resource<Brush>("AccentBrush");
        public static Brush Fill1 => Ui.Resource<Brush>("Fill1Brush");
        public static Brush Hairline => Ui.Resource<Brush>("LineBrush");
        public static Style Res(string key) => Ui.Resource<Style>(key);

        /// <summary>The screen's side margin (48 dp on Android TV).</summary>
        public const double Pad = 96;

        // ---- pictures ----

        /// <summary>A library picture's address with the token and width; the token goes only to the library's own server.</summary>
        public static string Library(string path, int width) =>
            string.IsNullOrEmpty(path) ? null : Urls.Media(AppSession.Api.BaseUrl, path, AppSession.Store.Current.Token, width);

        /// <summary>A picture from TMDB: an absolute address that is used as is (no library token ever goes with it).</summary>
        public static string Remote(string url) => string.IsNullOrWhiteSpace(url) ? null : url;

        /// <summary>Art with rounded corners (the ArtBox does not clip itself).</summary>
        public static FrameworkElement Art(string url, string bg, string name, double width, double height, double corner, int decode = 400, double titleSize = 28)
        {
            var art = new ArtBox { ImageUrl = url, Bg = bg, Title = name ?? "", TitleSize = titleSize, DecodeWidth = decode };
            var host = new Grid { Width = width, Height = height };
            host.Children.Add(art);
            RoundedClip.Apply(host, corner);
            return host;
        }

        // ---- text ----

        public static TextBlock Text(string text, double size, Brush color = null, FontWeight? weight = null, double lineHeight = 0, int maxLines = 0, bool italic = false, double spacing = 0)
        {
            var t = new TextBlock
            {
                Text = text ?? "", FontSize = size, Foreground = color ?? Ink, TextWrapping = TextWrapping.WrapWholeWords,
                TextTrimming = TextTrimming.CharacterEllipsis,
            };
            if (weight != null) t.FontWeight = weight.Value;
            if (lineHeight > 0) t.LineHeight = lineHeight;
            if (maxLines > 0) t.MaxLines = maxLines;
            if (italic) t.FontStyle = Windows.UI.Text.FontStyle.Italic;
            if (spacing != 0) t.CharacterSpacing = (int)spacing;
            return t;
        }

        /// <summary>A section heading (18 sp on Android).</summary>
        public static TextBlock Heading(string text) => Text(text, 36, Ink, FontWeights.SemiBold);

        public static FrameworkElement StatusDot(Brush color, string text)
        {
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 14, VerticalAlignment = VerticalAlignment.Center };
            row.Children.Add(new Ellipse { Width = 16, Height = 16, Fill = color, VerticalAlignment = VerticalAlignment.Center });
            row.Children.Add(Text(text, 28, Ink2));
            return row;
        }

        public static FrameworkElement BadgePill(string badge)
        {
            var colour = Tachyon.Core.Design.Palette.Badge(badge);
            var label = Tachyon.Core.Design.Palette.BadgeLabel(badge);
            if (!colour.HasValue || label == null) return null;
            var pill = new Border
            {
                CornerRadius = new CornerRadius(20), Padding = new Thickness(18, 6, 18, 6), HorizontalAlignment = HorizontalAlignment.Left,
                Background = Ui.Brush((colour.Value & 0x00FFFFFFu) | 0x4D000000u),
                Child = Text(label, 24, Ink, FontWeights.SemiBold),
            };
            return pill;
        }

        // ---- buttons ----

        public static Button Primary(string label, string glyph, RoutedEventHandler click, string key = null)
        {
            var b = new Button { Style = Res("PrimaryButtonStyle"), Tag = key };
            if (glyph == null) b.Content = label;
            else
            {
                var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
                row.Children.Add(new TIcon { Glyph = glyph, Size = 28, VerticalAlignment = VerticalAlignment.Center });
                row.Children.Add(new TextBlock { Text = label, VerticalAlignment = VerticalAlignment.Center });
                b.Content = row;
            }
            b.Click += click;
            return b;
        }

        public static Button Secondary(string label, RoutedEventHandler click, string key = null, bool enabled = true)
        {
            var b = new Button { Style = Res("TButtonStyle"), Content = label, Tag = key, IsEnabled = enabled };
            b.Click += click;
            return b;
        }

        public static ToggleButton Toggle(string label, bool on, RoutedEventHandler click, string key = null, bool enabled = true)
        {
            var b = new ToggleButton { Style = Res("TToggleStyle"), Content = label, IsChecked = on, Tag = key, IsEnabled = enabled };
            b.Click += click;
            return b;
        }

        /// <summary>The title page's round buttons: an icon, lit when on.</summary>
        public static ToggleButton IconToggle(string glyph, string name, bool on, RoutedEventHandler click, string key = null)
        {
            var b = new ToggleButton { Style = Res("TToggleStyle"), Width = 64, Padding = new Thickness(0), IsChecked = on, Tag = key, Content = new TIcon { Glyph = glyph, Size = 30 } };
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(b, name);
            b.Click += click;
            return b;
        }

        public static Button IconButton(string glyph, string name, RoutedEventHandler click, string key = null)
        {
            var b = new Button { Style = Res("IconButtonStyle"), Tag = key, Content = new TIcon { Glyph = glyph, Size = 30 } };
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(b, name);
            b.Click += click;
            return b;
        }

        /// <summary>A small pill (SmallPill in Components.kt): the episode's own actions.</summary>
        public static Button Pill(string label, bool on, RoutedEventHandler click, string key = null, bool enabled = true)
        {
            var b = new Button
            {
                Style = Res("TButtonStyle"), Content = label, FontSize = 24, MinHeight = 52, Padding = new Thickness(24, 0, 24, 0), Tag = key, IsEnabled = enabled,
                Foreground = on ? Accent : Ink2,
            };
            b.Click += click;
            return b;
        }

        /// <summary>A card that is one big button (an episode, a season, a person, a poster): no surface, the focus ring around it.</summary>
        public static Button CardButton(UIElement content, RoutedEventHandler click, string key = null, string name = null)
        {
            var b = new Button { Style = Res("CardButtonStyle"), Content = content, Tag = key, HorizontalContentAlignment = HorizontalAlignment.Stretch };
            if (name != null) Windows.UI.Xaml.Automation.AutomationProperties.SetName(b, name);
            b.Click += click;
            return b;
        }

        /// <summary>The glass card behind an episode or a season (Thin glass: a hairline and a faint fill).</summary>
        public static Border Glass(UIElement child, double padding)
        {
            return new Border
            {
                Background = Fill1, BorderBrush = Hairline, BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(32),
                Padding = new Thickness(padding), Child = child,
            };
        }

        // ---- a season (or episode) with its Request button ----

        public static FrameworkElement RequestRow(
            string title, string detail, bool requested, bool busy, bool compact, bool showRequest,
            UIElement leading, RoutedEventHandler onRequest, RoutedEventHandler onOpen = null, string key = null, FocusMemory memory = null)
        {
            var grid = new Grid { ColumnSpacing = 24, Padding = new Thickness(0, 8, 0, 8) };
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            var words = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
            words.Children.Add(Text(title, 30, Ink, FontWeights.SemiBold));
            if (!string.IsNullOrWhiteSpace(detail)) words.Children.Add(Text(detail, 26, Ink2));

            if (onOpen != null)
            {
                // the words are a button too (a season that opens its episodes)
                var open = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 24 };
                if (leading != null) open.Children.Add(leading);
                open.Children.Add(words);
                var hit = CardButton(open, onOpen, key, title);
                memory?.Track(hit);
                Grid.SetColumnSpan(hit, 2);
                grid.Children.Add(hit);
            }
            else
            {
                if (leading != null) grid.Children.Add(leading);
                Grid.SetColumn(words, 1);
                grid.Children.Add(words);
            }

            if (requested)
            {
                var done = Text("Requested", 26, Ink2, FontWeights.SemiBold);
                done.VerticalAlignment = VerticalAlignment.Center;
                Grid.SetColumn(done, 2);
                grid.Children.Add(done);
            }
            else if (showRequest)
            {
                var label = busy ? "Requesting…" : "Request";
                var button = compact ? Pill(label, false, onRequest, key == null ? null : key + ":request") : Secondary(label, onRequest, key == null ? null : key + ":request");
                memory?.Track(button);
                button.VerticalAlignment = VerticalAlignment.Center;
                Grid.SetColumn(button, 2);
                grid.Children.Add(button);
            }
            return grid;
        }

        // ---- About, Cast and Crew, More like this ----

        /// <summary>"About": label and value rows and a link to IMDb. Null when there is nothing to say.</summary>
        public static FrameworkElement About(IList<KeyValuePair<string, string>> rows, string imdbId)
        {
            if (rows.Count == 0 && string.IsNullOrWhiteSpace(imdbId)) return null;
            var panel = new StackPanel { Spacing = 16, Margin = new Thickness(0, 32, 0, 0) };
            panel.Children.Add(Heading("About"));
            // One stop for all of it: Down has somewhere to go and the page scrolls to it, without a press per line.
            var facts = new StackPanel { Spacing = 16, MaxWidth = 1280 };
            void Line(string label, string value, Brush color)
            {
                var item = new StackPanel();
                item.Children.Add(Text(label, 24, Ink3));
                item.Children.Add(Text(value, 28, color, lineHeight: 38));
                facts.Children.Add(item);
            }
            foreach (var row in rows) Line(row.Key, row.Value, Ink2);
            var imdb = !string.IsNullOrWhiteSpace(imdbId);
            if (imdb) Line("IMDb", imdbId, Accent);
            var stop = CardButton(facts, async (s, e) =>
            {
                if (!imdb) return;
                try { await Launcher.LaunchUriAsync(new Uri(TitleLogic.ImdbUrl(imdbId))); }
                catch (Exception) { /* no browser here: nothing to open */ }
            }, "about", string.Join(", ", rows.Select(r => r.Key + ": " + r.Value)) + (imdb ? ", opens IMDb" : ""));
            stop.HorizontalAlignment = HorizontalAlignment.Left;
            stop.Padding = new Thickness(16);
            stop.Margin = new Thickness(-16, 0, 0, 0);
            panel.Children.Add(stop);
            return panel;
        }

        /// <summary>Cast or crew: a round photo, the name and the part (or job). Focusable so the row scrolls with the D-pad.</summary>
        public static FrameworkElement PeopleRow(string title, IEnumerable<TmdbPerson> people, string keyPrefix)
        {
            var panel = new StackPanel { Spacing = 12, Margin = new Thickness(0, 24, 0, 0) };
            panel.Children.Add(Heading(title));
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 24, Padding = new Thickness(Pad, 24, Pad, 24) };
            var i = 0;
            foreach (var p in people)
            {
                var photo = new Grid { Width = 144, Height = 144 };
                photo.Children.Add(new Border { Background = Fill1 });
                if (!string.IsNullOrWhiteSpace(p.Photo)) photo.Children.Add(new ArtBox { ImageUrl = Remote(p.Photo), Bg = "#1A1E2A", DecodeWidth = 200 });
                else photo.Children.Add(new TextBlock
                {
                    Text = string.IsNullOrEmpty(p.Name) ? "?" : p.Name.Substring(0, 1).ToUpperInvariant(), FontSize = 44, FontWeight = FontWeights.SemiBold,
                    Foreground = Ink2, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center,
                });
                RoundedClip.Apply(photo, 72);

                var col = new StackPanel { Width = 168, Spacing = 8, HorizontalAlignment = HorizontalAlignment.Center };
                photo.HorizontalAlignment = HorizontalAlignment.Center;
                col.Children.Add(photo);
                var name = Text(p.Name, 25, Ink, FontWeights.Medium, 32, 2);
                name.TextAlignment = TextAlignment.Center;
                col.Children.Add(name);
                if (p.Sub != null)
                {
                    var sub = Text(p.Sub, 23, Ink2, lineHeight: 30, maxLines: 2);
                    sub.TextAlignment = TextAlignment.Center;
                    col.Children.Add(sub);
                }
                row.Children.Add(CardButton(col, (s, e) => { }, keyPrefix + ":" + i++, p.Sub == null ? p.Name : p.Name + ", " + p.Sub));
            }
            panel.Children.Add(new ScrollViewer { Style = Res("RowScrollerStyle"), Content = row, Margin = new Thickness(-Pad, 0, -Pad, 0) });
            return panel;
        }

        /// <summary>Other things like this one: what the library has opens its page, the rest opens this kind of page.</summary>
        public static FrameworkElement MoreLikeThis(IEnumerable<TmdbMore> items, Action<TmdbMore> open)
        {
            var panel = new StackPanel { Spacing = 12, Margin = new Thickness(0, 24, 0, 0) };
            panel.Children.Add(Heading("More like this"));
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 24, Padding = new Thickness(Pad, 24, Pad, 24) };
            foreach (var m in items)
            {
                var item = m;
                var card = new PosterCard
                {
                    Title = m.Title, Meta = m.Year?.ToString() ?? "", ImageUrl = Remote(m.Poster), Bg = "#1A1E2A",
                };
                Windows.UI.Xaml.Automation.AutomationProperties.SetName(card, m.Title + (m.Year != null ? ", " + m.Year : "") + (m.TitleId != null ? ", in your library" : ", not in your library"));
                card.Click += (s, e) => open(item);
                row.Children.Add(card);
            }
            panel.Children.Add(new ScrollViewer { Style = Res("RowScrollerStyle"), Content = row, Margin = new Thickness(-Pad, 0, -Pad, 0) });
            return panel;
        }

        // ---- focus ----

        /// <summary>The first control that can take focus inside an element (used to start a dialog on its first choice).</summary>
        public static Control FirstFocusable(DependencyObject root)
        {
            if (root == null) return null;
            if (root is Control c && c.IsTabStop && c.IsEnabled && c.Visibility == Visibility.Visible && !(root is ScrollViewer)) return c;
            var n = VisualTreeHelper.GetChildrenCount(root);
            for (var i = 0; i < n; i++)
            {
                var found = FirstFocusable(VisualTreeHelper.GetChild(root, i));
                if (found != null) return found;
            }
            return null;
        }
    }

    /// <summary>
    /// A page that is rebuilt from its data whenever it changes keeps the person's place: remember which control had
    /// focus (by its Tag), rebuild, then focus the control with the same Tag.
    /// </summary>
    internal sealed class FocusMemory
    {
        readonly Dictionary<string, Control> controls = new Dictionary<string, Control>();
        readonly List<string> order = new List<string>();
        List<string> before = new List<string>(); // the order of the page that was just replaced

        public string Current()
        {
            var el = Windows.UI.Xaml.Input.FocusManager.GetFocusedElement() as FrameworkElement;
            return el?.Tag as string;
        }

        /// <summary>Call for every focusable control as the page is built.</summary>
        public T Track<T>(T control) where T : Control
        {
            if (control.Tag is string key)
            {
                if (!controls.ContainsKey(key)) order.Add(key);
                controls[key] = control;
            }
            return control;
        }

        public void Clear() { before = new List<string>(order); controls.Clear(); order.Clear(); }

        /// <summary>Puts focus back on what had it; otherwise on the fallback key; otherwise on nothing.</summary>
        public bool Restore(string key, string fallback = null)
        {
            Control c;
            // the control is gone (a Request button became "Requested"): the next one down, not back up to the top
            var kept = TitleLogic.FocusKeyAfterRebuild(before, key, k => controls.TryGetValue(k, out var x) && x.IsEnabled);
            if (kept != null && controls.TryGetValue(kept, out c)) return c.Focus(FocusState.Programmatic);
            if (fallback != null && controls.TryGetValue(fallback, out c) && c.IsEnabled) return c.Focus(FocusState.Programmatic);
            return false;
        }

        /// <summary>Focus on the fallback key, else on the first control built that can take it.</summary>
        public bool RestoreOrFirst(string key, string fallback)
        {
            if (Restore(key, fallback)) return true;
            foreach (var k in order)
                if (controls[k].IsEnabled && controls[k].Focus(FocusState.Programmatic)) return true;
            return false;
        }

        public bool Has(string key) => controls.ContainsKey(key);
    }
}
