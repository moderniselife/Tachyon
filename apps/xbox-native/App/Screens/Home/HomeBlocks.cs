using System;
using System.Collections.Generic;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.Home
{
    /// <summary>The pieces Home and the category page are built from: rows of cards, the Top 10, tags, mood tiles and the weekend band.</summary>
    static class HomeBlocks
    {
        const int PosterHeight = 336; // a PosterCard's art: 224 wide, 2:3

        static Brush Res(string key) => (Brush)Application.Current.Resources[key];
        static Style Sty(string key) => (Style)Application.Current.Resources[key];

        // ---- cards ----

        public static PosterCard Poster(TitleCard c, string surface, int slot)
        {
            var card = new PosterCard
            {
                Title = c.Title, Meta = c.Meta, Bg = c.Art?.Bg, Badge = c.Badge, Progress = c.Progress ?? 0,
                ImageUrl = HomeNav.Poster(c.Art),
            };
            card.Click += (s, e) => HomeNav.Open(c, surface, slot);
            ImpressionTracker.Attach(card, c, surface, slot);
            return card;
        }

        public static LandscapeCard Landscape(TitleCard c, string surface, int slot)
        {
            var card = new LandscapeCard
            {
                Title = HomeLayout.CardTitle(c), Meta = HomeLayout.CardMeta(c), Bg = c.Art?.Bg, Badge = c.Badge, Progress = c.Progress ?? 0,
                ImageUrl = HomeNav.Thumb(c.Art),
            };
            card.Click += (s, e) => HomeNav.Open(c, surface, slot);
            ImpressionTracker.Attach(card, c, surface, slot);
            return card;
        }

        /// <summary>A card that plays when chosen: the controller's Menu button (or a right click) opens the show's page instead.
        /// It was an (i) button under every card, one more stop on the way down the page.</summary>
        public static FrameworkElement WithInfo(LandscapeCard card, TitleCard c)
        {
            var target = HomeLayout.InfoTarget(c);
            if (target != null) Ui.OnMenu(card, () => HomeNav.OpenTitle(target));
            return card;
        }

        static string MenuHint => (Shell.PcInput.IsXbox ? "Press Menu (\u2630)" : "Right-click") + " on a card for all its episodes";

        /// <summary>A short label on a card ("84 min", "New episodes", "Request").</summary>
        public static Border Tag(string text)
        {
            return new Border
            {
                Background = new SolidColorBrush(Windows.UI.Color.FromArgb(0x99, 0x0B, 0x0C, 0x10)),
                CornerRadius = new CornerRadius(20),
                Padding = new Thickness(14, 4, 14, 6),
                IsHitTestVisible = false,
                Child = new TextBlock { Text = text, FontSize = 21, FontWeight = Windows.UI.Text.FontWeights.SemiBold, Foreground = Res("InkBrush"), MaxLines = 1 },
            };
        }

        /// <summary>A poster card with a tag on its bottom edge.</summary>
        public static FrameworkElement WithTag(UIElement card, string tag)
        {
            var grid = new Grid();
            grid.Children.Add(card);
            var t = Tag(tag);
            t.HorizontalAlignment = HorizontalAlignment.Left;
            t.VerticalAlignment = VerticalAlignment.Top;
            t.Margin = new Thickness(12, PosterHeight - 56, 0, 0);
            grid.Children.Add(t);
            return grid;
        }

        /// <summary>A title the server doesn't have, among a row's cards: its page, where it can be requested.</summary>
        public static StackPanel RequestPoster(RequestSuggestion r, string label = null)
        {
            var art = new ArtBox { ImageUrl = HomeNav.Url(r.Poster, 400), Title = r.Title, TitleSize = 28, Bg = "#1B1D26" };
            var face = new Grid();
            face.Children.Add(art);
            var tag = Tag(label ?? (r.Requested ? "Requested" : "Request"));
            tag.HorizontalAlignment = HorizontalAlignment.Left;
            tag.VerticalAlignment = VerticalAlignment.Bottom;
            tag.Margin = new Thickness(12);
            face.Children.Add(tag);
            RoundedClip.Apply(face, 14);
            var hit = new Button { Style = Sty("CardButtonStyle"), Width = 224, Height = PosterHeight, Content = face, Padding = new Thickness(0) };
            hit.Click += (s, e) => HomeNav.OpenTmdb(r.MediaType, r.TmdbId);
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(hit, r.Title + ", not on the server, " + (r.Requested ? "requested" : "can be requested"));
            var stack = new StackPanel { Spacing = 12, Width = 224 };
            stack.Children.Add(hit);
            stack.Children.Add(new TextBlock { Text = r.Title, Style = Sty("BodyStyle"), LineHeight = 30, TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis, Foreground = Res("InkBrush") });
            return stack;
        }

        // ---- rows ----

        public static StackPanel RowStack() => new StackPanel { Style = Sty("RowStackStyle") };

        const int FirstCards = 10, MoreCards = 6;

        /// <summary>
        /// A row that builds the cards you can see and a few more, then the rest as you get near them. Home has hundreds of cards, and
        /// building and laying out every one made each press on the D-pad slower.
        /// </summary>
        public static ScrollViewer LazyScroller(StackPanel stack, List<Func<UIElement>> cards)
        {
            var built = 0;
            void Build(int more)
            {
                for (var end = Math.Min(cards.Count, built + more); built < end; built++) stack.Children.Add(cards[built]());
            }
            Build(FirstCards);
            var scroller = Scroller(stack);
            if (built == cards.Count) return scroller;
            stack.GotFocus += (s, e) =>
            {
                if (built == cards.Count) return;
                var at = e.OriginalSource as DependencyObject;
                while (at != null && !ReferenceEquals(VisualTreeHelper.GetParent(at), stack)) at = VisualTreeHelper.GetParent(at);
                if (at is UIElement card && stack.Children.IndexOf(card) >= built - MoreCards) Build(MoreCards);
            };
            scroller.ViewChanged += (s, e) =>
            {
                if (built < cards.Count && scroller.HorizontalOffset + scroller.ViewportWidth * 1.5 > scroller.ExtentWidth) Build(MoreCards);
            };
            return scroller;
        }

        /// <summary>The last card of a row that has a page of its own.</summary>
        static Button SeeAllCard(string what, double width, double height, Action open)
        {
            var words = new StackPanel { Spacing = 12, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
            words.Children.Add(new TIcon { Glyph = "Chevron", Size = 44, HorizontalAlignment = HorizontalAlignment.Center });
            words.Children.Add(new TextBlock { Text = "See all", FontSize = 26, FontWeight = Windows.UI.Text.FontWeights.SemiBold, Foreground = Res("InkBrush") });
            var b = new Button
            {
                Style = Sty("CardButtonStyle"), Width = width, Height = height, VerticalAlignment = VerticalAlignment.Top,
                Content = new Border { Background = Res("SurfaceBrush"), CornerRadius = new CornerRadius(14), Child = words },
            };
            b.Click += (s, e) => open();
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(b, "See all: " + what);
            return b;
        }

        public static ScrollViewer Scroller(StackPanel stack) => new ScrollViewer { Style = Sty("RowScrollerStyle"), Content = stack };

        /// <summary>A recommendation row: its title (a "See all" when Home names a category), its line, and the cards.</summary>
        public static SectionRow Row(HomeBlock block)
        {
            var row = block.Row;
            var about = block.About;
            var section = new SectionRow { Title = row.Title };
            if (!string.IsNullOrEmpty(about?.Category))
            {
                var category = about.Category;
                section.TitleClicked += (s, e) => HomeNav.OpenCategory(category);
            }
            var stack = RowStack();
            var cards = new StackPanel { Orientation = Orientation.Vertical };
            var line = !string.IsNullOrWhiteSpace(about?.Subtitle) ? about.Subtitle
                : block.Landscape && row.Items.Any(c => HomeLayout.InfoTarget(c) != null) ? MenuHint : null;
            if (line != null)
            {
                cards.Children.Add(new TextBlock
                {
                    Text = line, FontSize = 24, Foreground = new SolidColorBrush(Windows.UI.Color.FromArgb(0x9E, 0xF2, 0xF3, 0xF5)),
                    Margin = new Thickness(96, -6, 96, -8),
                });
            }
            var all = new List<Func<UIElement>>();
            for (var i = 0; i < row.Items.Count; i++)
            {
                var c = row.Items[i];
                var slot = i;
                if (block.Landscape) all.Add(() => WithInfo(Landscape(c, row.Id, slot), c));
                else
                {
                    string tag = null;
                    about?.Tags?.TryGetValue(c.Id, out tag);
                    all.Add(() => string.IsNullOrEmpty(tag) ? (FrameworkElement)Poster(c, row.Id, slot) : WithTag(Poster(c, row.Id, slot), tag));
                }
                if (i == block.RequestAt && about != null)
                    foreach (var r in about.Requests) all.Add(() => RequestPoster(r));
            }
            if (!string.IsNullOrEmpty(about?.Category))
            {
                var category = about.Category;
                all.Add(() => block.Landscape ? SeeAllCard(row.Title, 360, 202.5, () => HomeNav.OpenCategory(category)) : SeeAllCard(row.Title, 224, PosterHeight, () => HomeNav.OpenCategory(category)));
            }
            cards.Children.Add(LazyScroller(stack, all));
            section.Content = cards;
            return section;
        }

        // ---- Top 10 ----

        /// <summary>A chart as a row of ranked posters (ChartRow in Charts.kt).</summary>
        public static SectionRow ChartRow(Chart chart, Action seeAll)
        {
            var section = new SectionRow { Title = chart.Name };
            if (seeAll != null) section.TitleClicked += (s, e) => seeAll();
            var stack = RowStack();
            stack.Spacing = 8;
            foreach (var item in chart.Items) stack.Children.Add(ChartCard(item));
            if (seeAll != null)
            {
                var last = SeeAllCard(chart.Name, 220, 330, seeAll);
                last.Margin = new Thickness(24, 0, 0, 0);
                stack.Children.Add(last);
            }
            section.Content = Scroller(stack);
            return section;
        }

        static FrameworkElement ChartCard(ChartItem item)
        {
            const double width = 220, height = 330;
            var numeral = RankNumeral(item.Rank, height);
            numeral.VerticalAlignment = VerticalAlignment.Bottom;

            var art = new ArtBox { ImageUrl = HomeNav.Url(item.Poster, 400), Title = item.Title, TitleSize = 24, Bg = "#1B1D26" };
            var face = new Grid();
            face.Children.Add(art);
            if (item.TitleId == null)
            {
                var tag = Tag(HomeLayout.ChartBadge(item));
                tag.HorizontalAlignment = HorizontalAlignment.Left;
                tag.VerticalAlignment = VerticalAlignment.Bottom;
                tag.Margin = new Thickness(10);
                face.Children.Add(tag);
            }
            RoundedClip.Apply(face, 16);
            var hit = new Button { Style = Sty("CardButtonStyle"), Width = width, Height = height, Padding = new Thickness(0), Content = face };
            hit.Click += (s, e) =>
            {
                if (item.TitleId != null) HomeNav.OpenTitle(item.TitleId);
                else HomeNav.OpenTmdb(item.MediaType, item.TmdbId);
            };
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(hit, "Number " + item.Rank + ", " + item.Title);
            // the poster tucks over the numeral's right edge, as on Android
            hit.Margin = new Thickness(-width * (item.Rank >= 10 ? 0.05 : 0.18), 0, 0, 0);

            var row = new StackPanel { Orientation = Orientation.Horizontal, Height = height, VerticalAlignment = VerticalAlignment.Center };
            row.Children.Add(numeral);
            row.Children.Add(hit);
            return row;
        }

        /// <summary>The Top 10 numeral: heavy, as tall as the poster, dark inside with a grey outline (Compose strokes the text; here the
        /// outline is the same numeral drawn grey a few pixels around the dark one).</summary>
        static FrameworkElement RankNumeral(int n, double height)
        {
            var size = height * 1.12;
            var grid = new Grid { IsHitTestVisible = false, VerticalAlignment = VerticalAlignment.Bottom, Margin = new Thickness(0, 0, 0, -height * 0.14) };
            TextBlock Make(Brush brush, double dx, double dy) => new TextBlock
            {
                Text = n.ToString(System.Globalization.CultureInfo.InvariantCulture), FontSize = size, FontWeight = Windows.UI.Text.FontWeights.ExtraBold,
                CharacterSpacing = -60, Foreground = brush, LineHeight = size, LineStackingStrategy = LineStackingStrategy.BlockLineHeight,
                RenderTransform = new TranslateTransform { X = dx, Y = dy },
                IsTextScaleFactorEnabled = false,
            };
            var grey = new SolidColorBrush(Windows.UI.Color.FromArgb(0xB0, 0xA0, 0xA4, 0xB0));
            foreach (var (dx, dy) in new[] { (3.0, 0.0), (-3.0, 0.0), (0.0, 3.0), (0.0, -3.0), (2.0, 2.0), (-2.0, -2.0), (2.0, -2.0), (-2.0, 2.0) })
                grid.Children.Add(Make(grey, dx, dy));
            grid.Children.Add(Make(Res("GroundBrush"), 0, 0));
            return grid;
        }

        // ---- moods and the band ----

        /// <summary>"In the mood for something…": a tile per mood, one row.</summary>
        public static SectionRow MoodsRow(Moods moods)
        {
            var section = new SectionRow { Title = moods.Title };
            var stack = RowStack();
            foreach (var tile in moods.Tiles) stack.Children.Add(MoodCard(tile));
            section.Content = Scroller(stack);
            return section;
        }

        static FrameworkElement MoodCard(MoodTile t)
        {
            var colour = Windows.UI.Color.FromArgb(255, 0x25, 0x26, 0x2C);
            if (Tachyon.Core.Design.Palette.TryParse(t.Color, out var argb)) colour = Windows.UI.Color.FromArgb(255, (byte)(argb >> 16), (byte)(argb >> 8), (byte)argb);
            var face = new Grid { Background = new SolidColorBrush(colour) };
            if (t.Art != null && !string.IsNullOrEmpty(t.Art.Poster))
            {
                var poster = new Border
                {
                    Width = 160, Height = 240, CornerRadius = new CornerRadius(12), Opacity = 0.85,
                    HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Top,
                    Margin = new Thickness(0, -28, -20, 0),
                    RenderTransformOrigin = new Windows.Foundation.Point(0.5, 0.5),
                    RenderTransform = new RotateTransform { Angle = 12 },
                    Child = new ArtBox { ImageUrl = HomeNav.Url(t.Art.Poster, 400), Bg = t.Art.Bg, Title = "" },
                };
                RoundedClip.Apply(poster, 12);
                face.Children.Add(poster);
            }
            face.Children.Add(new TextBlock
            {
                Text = t.Name, FontSize = 36, FontWeight = Windows.UI.Text.FontWeights.SemiBold, Foreground = Res("InkBrush"),
                HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Bottom,
                Margin = new Thickness(24, 0, 120, 20), TextWrapping = TextWrapping.WrapWholeWords, MaxLines = 2, TextTrimming = TextTrimming.CharacterEllipsis,
            });
            RoundedClip.Apply(face, 14);
            var hit = new Button { Style = Sty("CardButtonStyle"), Width = 440, Height = 192, Padding = new Thickness(0), Content = face };
            hit.Click += (s, e) => HomeNav.OpenCategory(t.Category);
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(hit, t.Name);
            return hit;
        }

        /// <summary>A collection shown big: its own backdrop, a few titles, and the way into all of it (BandView).</summary>
        public static FrameworkElement BandView(Band band)
        {
            var root = new Grid();
            CalmScrollView.SetWhole(root, true);
            if (!string.IsNullOrEmpty(band.Backdrop))
                root.Children.Add(new ArtBox { ImageUrl = HomeNav.Url(band.Backdrop, 1920), DecodeWidth = 1920, Opacity = 0.45, Title = "", IsHitTestVisible = false });
            var fade = new LinearGradientBrush { StartPoint = new Windows.Foundation.Point(0, 0), EndPoint = new Windows.Foundation.Point(0, 1) };
            var ground = Windows.UI.Color.FromArgb(255, 0x0B, 0x0C, 0x10);
            fade.GradientStops.Add(new GradientStop { Color = ground, Offset = 0 });
            fade.GradientStops.Add(new GradientStop { Color = Windows.UI.Color.FromArgb(0x80, 0x0B, 0x0C, 0x10), Offset = 0.3 });
            fade.GradientStops.Add(new GradientStop { Color = Windows.UI.Color.FromArgb(0xBF, 0x0B, 0x0C, 0x10), Offset = 0.75 });
            fade.GradientStops.Add(new GradientStop { Color = ground, Offset = 1 });
            root.Children.Add(new Border { Background = fade, IsHitTestVisible = false });

            var column = new StackPanel { Spacing = 24, Padding = new Thickness(0, 64, 0, 64) };
            var head = new StackPanel { Spacing = 8, Margin = new Thickness(96, 0, 96, 0) };
            head.Children.Add(new TextBlock { Text = band.Eyebrow, FontSize = 28, FontWeight = Windows.UI.Text.FontWeights.SemiBold, Foreground = Res("AccentBrush") });
            head.Children.Add(new TextBlock { Text = band.Title, FontSize = 72, FontWeight = Windows.UI.Text.FontWeights.Bold, CharacterSpacing = -30, Foreground = Res("InkBrush") });
            head.Children.Add(new TextBlock { Text = band.Subtitle, FontSize = 32, Foreground = new SolidColorBrush(Windows.UI.Color.FromArgb(0xB8, 0xF2, 0xF3, 0xF5)) });
            column.Children.Add(head);

            var stack = RowStack();
            stack.Spacing = 24;
            for (var i = 0; i < band.Items.Count; i++) stack.Children.Add(BandCard(band, band.Items[i]));
            column.Children.Add(Scroller(stack));

            var see = new Button { Style = Sty("PrimaryButtonStyle"), Content = "See the collection", Margin = new Thickness(96, 0, 0, 0), HorizontalAlignment = HorizontalAlignment.Left };
            var category = band.Category;
            see.Click += (s, e) => HomeNav.OpenCategory(category);
            column.Children.Add(see);
            root.Children.Add(column);
            return root;
        }

        static FrameworkElement BandCard(Band band, TitleCard c)
        {
            var art = new ArtBox { ImageUrl = HomeNav.Thumb(c.Art), Bg = c.Art?.Bg, Title = c.Title, TitleSize = 28, DecodeWidth = 640 };
            var face = new Grid();
            face.Children.Add(art);
            RoundedClip.Apply(face, 14);
            var hit = new Button { Style = Sty("CardButtonStyle"), Width = 480, Height = 270, Padding = new Thickness(0), Content = face };
            hit.Click += (s, e) => HomeNav.Open(c);
            var stack = new StackPanel { Spacing = 8, Width = 480 };
            stack.Children.Add(hit);
            stack.Children.Add(new TextBlock { Text = c.Title, FontSize = 26, FontWeight = Windows.UI.Text.FontWeights.SemiBold, Foreground = Res("InkBrush"), TextTrimming = TextTrimming.CharacterEllipsis, MaxLines = 1 });
            string detail = null;
            band.Details?.TryGetValue(c.Id, out detail);
            if (!string.IsNullOrEmpty(detail))
                stack.Children.Add(new TextBlock { Text = detail, FontSize = 24, Foreground = new SolidColorBrush(Windows.UI.Color.FromArgb(0xA6, 0xF2, 0xF3, 0xF5)), MaxLines = 1 });
            return stack;
        }
    }
}
