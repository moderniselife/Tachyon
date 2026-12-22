using System;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Home;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.NewHotScreens
{
    /// <summary>
    /// New &amp; Hot (NewHotScreen in Android's NewHot.kt and NewHotForYou.kt): For you (coming this week, the country's Top 10,
    /// what everyone here watches, what just arrived), Top 10 from one service's own chart, Coming soon, and the account's
    /// requests. The country sits on the title line and sets all of them.
    /// </summary>
    public sealed partial class NewHotPage : Page
    {
        readonly ScrollViewer scroll = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle") };
        readonly StackPanel body = new StackPanel { Spacing = 28, Padding = new Thickness(0, 24, 0, 120) };
        readonly StackPanel tabRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
        readonly Button regionButton = new Button { Style = RequestUi.Res<Style>("TButtonStyle"), VerticalAlignment = VerticalAlignment.Center };
        readonly StackPanel content = new StackPanel { Spacing = 28 };
        readonly RequestUi.FocusKeeper focus = new RequestUi.FocusKeeper();
        NewHotVm vm;
        string tabsFor;
        string service;
        bool films;
        bool allTop;
        bool focusedOnce;

        public NewHotPage()
        {
            NavigationCacheMode = NavigationCacheMode.Enabled;
            var head = new Grid { Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            head.Children.Add(new TextBlock { Text = "New & Hot", Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush") });
            Grid.SetColumn(regionButton, 1);
            head.Children.Add(regionButton);
            body.Children.Add(head);
            body.Children.Add(Chips.Scroller(tabRow));
            body.Children.Add(content);
            scroll.Content = body;
            Content = scroll;
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            var target = (e.Parameter as string)?.Split('|');
            if (vm != null)
            {
                // coming back: everything is as it was, unless Home's Top 10 row sent us to one chart
                if (target != null && target.Length == 3 && target[0] == "top") { service = target[1]; films = target[2] == "films"; _ = vm.ShowAsync(NewHotTab.Top10); Render(); }
                return;
            }
            if (target != null && target.Length == 3 && target[0] == "top") { service = target[1]; films = target[2] == "films"; }
            vm = new NewHotVm(AppSession.Api);
            vm.PropertyChanged += OnVm;
            Render();
            _ = vm.StartAsync();
            if (target != null && target.Length == 3 && target[0] == "top") _ = vm.ShowAsync(NewHotTab.Top10);
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        // ---- the page ----

        void Render()
        {
            BuildHeader();
            var keep = focus.Current();
            focus.Clear();
            content.Children.Clear();
            switch (vm.Tab)
            {
                case NewHotTab.ForYou:
                case NewHotTab.ComingSoon: BuildForYouOrComing(); break;
                case NewHotTab.Top10: BuildTopTen(); break;
                default: BuildRequested(); break;
            }
            RegisterTabs();
            if (keep != null) { var idle = Dispatcher.RunIdleAsync(a => focus.Restore(keep)); }
            else if (!focusedOnce && !vm.ForYouLoading && !vm.ChartsLoading)
            {
                focusedOnce = true;
                var idle = Dispatcher.RunIdleAsync(a => focus.FocusFirst());
            }
        }

        void BuildHeader()
        {
            // the tabs are rebuilt only when the set of them changes, so focus stays on the one just chosen
            var signature = string.Join(",", vm.Tabs);
            if (signature != tabsFor)
            {
                tabsFor = signature;
                tabRow.Children.Clear();
                foreach (var t in vm.Tabs)
                    tabRow.Children.Add(Chips.Make(t.ToString(), NewHotVm.TabLabel(t), t == vm.Tab, OnTab));
            }
            Chips.Select(tabRow, vm.Tab.ToString());

            var regions = vm.Charts?.Regions;
            if (regions != null && regions.Count > 1)
            {
                var chosen = regions.FirstOrDefault(r => r.Code == (vm.Charts.Region ?? vm.Region));
                regionButton.Content = (chosen?.Name ?? "Country") + "  ▾";
                var menu = new MenuFlyout();
                foreach (var r in regions)
                {
                    var code = r.Code;
                    var item = new MenuFlyoutItem { Text = r.Name };
                    item.Click += (s, e) => _ = vm.PickRegionAsync(code);
                    menu.Items.Add(item);
                }
                regionButton.Flyout = menu;
                regionButton.Visibility = Visibility.Visible;
            }
            else regionButton.Visibility = Visibility.Collapsed;
        }

        void RegisterTabs()
        {
            foreach (var b in tabRow.Children.OfType<Windows.UI.Xaml.Controls.Primitives.ToggleButton>())
                focus.Reg("tab:" + (string)b.Tag, b);
        }

        void OnTab(object sender, RoutedEventArgs e)
        {
            var key = (string)((FrameworkElement)sender).Tag;
            NewHotTab tab;
            if (Enum.TryParse(key, out tab)) _ = vm.ShowAsync(tab);
        }

        UIElement Busy() => new Grid { Height = 200, Children = { new Spinner() } };

        UIElement Problem(string message, Action retry)
        {
            var view = new ErrorView { Message = message, Height = 260, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            view.Retry += (s, e) => retry();
            return view;
        }

        // ---- For you and Coming soon ----

        void BuildForYouOrComing()
        {
            if (vm.ForYou == null)
            {
                content.Children.Add(vm.ForYouError != null ? Problem(vm.ForYouError, () => _ = vm.RefreshAsync()) : Busy());
                return;
            }
            var data = vm.ForYou;
            content.Children.Add(ChipBar(data));
            if (vm.Tab == NewHotTab.ForYou)
            {
                BuildComing(data.Coming, data.ComingTitle ?? "Coming this week",
                    data.ComingSubtitle ?? "New seasons of shows you watch, and films like the ones you finish",
                    "Nothing dated yet for what you watch. Coming soon looks further ahead.");
                if (data.Top != null && data.Top.Items.Count > 0) BuildTop(data.Top);
                if (data.Watching.Count > 0) BuildWatching(data);
                if (data.Arrived.Count > 0) BuildArrived(data);
            }
            else
            {
                BuildComing(data.Coming, "Coming soon",
                    "The next two months: new seasons of shows you watch, what you asked for, and films like the ones you finish",
                    "Nothing dated in the next two months yet.");
            }
        }

        UIElement ChipBar(NewHotData data)
        {
            var row = new StackPanel();
            foreach (var c in data.Chips)
            {
                var chip = Chips.Make(c.Id, c.Name, c.Id == vm.Chip, (s, e) => _ = vm.PickChipAsync((string)((FrameworkElement)s).Tag));
                row.Children.Add(chip);
            }
            var scroller = Chips.Scroller(row);
            foreach (var b in row.Children.OfType<Windows.UI.Xaml.Controls.Primitives.ToggleButton>()) focus.Reg("chip:" + (string)b.Tag, b);
            return scroller;
        }

        UIElement Head(string title, string subtitle)
        {
            var stack = new StackPanel { Spacing = 4, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            stack.Children.Add(new TextBlock { Text = title, Style = RequestUi.Res<Style>("RowTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush") });
            if (!string.IsNullOrWhiteSpace(subtitle)) stack.Children.Add(new TextBlock { Text = subtitle, Style = RequestUi.Res<Style>("MetaStyle"), TextWrapping = TextWrapping.WrapWholeWords });
            return stack;
        }

        void BuildComing(System.Collections.Generic.List<NewHotComing> items, string title, string subtitle, string empty)
        {
            content.Children.Add(Head(title, subtitle));
            if (items.Count == 0)
            {
                content.Children.Add(RequestUi.Note(empty));
                return;
            }
            // three to a line, as on Android TV
            var grid = new Grid { Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0), ColumnSpacing = 24, RowSpacing = 32 };
            for (var c = 0; c < 3; c++) grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            for (var i = 0; i < items.Count; i++)
            {
                if (i % 3 == 0) grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
                var entry = ComingEntry(items[i], "coming:" + vm.Tab + ":" + i);
                Grid.SetRow(entry, i / 3);
                Grid.SetColumn(entry, i % 3);
                grid.Children.Add(entry);
            }
            content.Children.Add(grid);
        }

        FrameworkElement ComingEntry(NewHotComing c, string key)
        {
            var parts = NewHotLogic.DayParts(c.Date);
            var day = new StackPanel { Width = 88, Margin = new Thickness(0, 4, 0, 0), HorizontalAlignment = HorizontalAlignment.Left };
            day.Children.Add(new TextBlock { Text = parts[0], Style = RequestUi.Res<Style>("MetaStyle"), FontWeight = Windows.UI.Text.FontWeights.SemiBold, HorizontalAlignment = HorizontalAlignment.Center });
            day.Children.Add(new TextBlock { Text = parts[1], FontSize = 44, FontWeight = Windows.UI.Text.FontWeights.Bold, Foreground = RequestUi.Res<Brush>("InkBrush"), HorizontalAlignment = HorizontalAlignment.Center });

            var card = new LandscapeCard { Title = c.Title, Meta = c.Reason, ImageUrl = RequestUi.Img(c.Backdrop, 640), Bg = "#17181E" };
            card.Click += (s, e) =>
            {
                if (c.TitleId != null) HomeNav.OpenTitle(c.TitleId);
                else if (c.TmdbId != null) HomeNav.OpenTmdb(c.MediaType, c.TmdbId.Value);
            };
            // all as wide as the card, or the button and words sat to the left of the picture
            var col = new StackPanel { Spacing = 12, Width = 360, HorizontalAlignment = HorizontalAlignment.Left };
            col.Children.Add(card);
            var action = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Left };
            col.Children.Add(action);
            ShowAction(action, c, false, key);
            if (!string.IsNullOrWhiteSpace(c.Tags))
                col.Children.Add(new TextBlock { Text = c.Tags, Style = RequestUi.Res<Style>("MetaStyle"), TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis });

            var row = new Grid { ColumnSpacing = 12 };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.Children.Add(day);
            Grid.SetColumn(col, 1);
            row.Children.Add(col);
            return row;
        }

        /// <summary>The entry's button ("Remind me", "Request") or, once done, a dot and words.</summary>
        void ShowAction(ContentControl host, NewHotComing c, bool done, string key)
        {
            var doneLabel = NewHotLogic.ComingDoneLabel(c, done);
            if (doneLabel != null) { host.Content = RequestUi.StatusDot("ready", doneLabel); return; }
            var label = NewHotLogic.ComingButtonLabel(c, done);
            if (label == null) { host.Content = null; return; }
            var b = RequestUi.Pill(label, null, true);
            b.Click += async (s, e) =>
            {
                b.IsEnabled = false;
                var ok = await vm.ActAsync(c);
                if (ok) ShowAction(host, c, true, key);
                else b.IsEnabled = true;
            };
            focus.Reg(key, b);
            host.Content = b;
        }

        // ---- the Top 10 for the chip ----

        void BuildTop(NewHotTopList top)
        {
            content.Children.Add(Head(top.Title, top.Subtitle));
            var shown = NewHotLogic.Shown(top, allTop);
            var grid = new Grid { Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0), ColumnSpacing = 40 };
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            for (var i = 0; i < shown.Count; i++)
            {
                if (i % 2 == 0) grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
                var entry = TopRow(shown[i]);
                Grid.SetRow(entry, i / 2);
                Grid.SetColumn(entry, i % 2);
                grid.Children.Add(entry);
            }
            content.Children.Add(grid);
            if (top.Items.Count > 4)
            {
                var more = RequestUi.Pill(allTop ? "Show fewer" : "See all " + top.Items.Count, () => { allTop = !allTop; Render(); }, false);
                more.HorizontalAlignment = HorizontalAlignment.Left;
                more.Margin = new Thickness(RequestUi.Gutter, 0, 0, 0);
                focus.Reg("top:all", more);
                content.Children.Add(more);
            }
        }

        FrameworkElement TopRow(NewHotTopEntry e)
        {
            var it = e.Item;
            var label = NewHotLogic.TopStatusLabel(e.Status);
            var row = new Grid { ColumnSpacing = 20, Padding = new Thickness(0, 8, 0, 8) };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(76) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var numeral = new TextBlock
            {
                Text = e.Rank.ToString(System.Globalization.CultureInfo.InvariantCulture), FontSize = e.Rank >= 10 ? 52 : 76, FontWeight = Windows.UI.Text.FontWeights.ExtraBold,
                Foreground = RequestUi.Res<Brush>("Ink2Brush"), HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center, IsTextScaleFactorEnabled = false,
            };
            row.Children.Add(numeral);
            var thumb = RequestUi.Thumb(it.Poster, it.Title, 64, 96, 200);
            Grid.SetColumn(thumb, 1);
            row.Children.Add(thumb);
            var text = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Spacing = 2 };
            text.Children.Add(new TextBlock { Text = it.Title, Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis });
            if (!string.IsNullOrWhiteSpace(e.Detail)) text.Children.Add(new TextBlock { Text = e.Detail, Style = RequestUi.Res<Style>("MetaStyle"), TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis });
            Grid.SetColumn(text, 2);
            row.Children.Add(text);
            var status = RequestUi.StatusDot(NewHotLogic.TopStatusTone(e.Status), label);
            Grid.SetColumn(status, 3);
            row.Children.Add(status);

            var hit = new Button { Style = RequestUi.Res<Style>("CardButtonStyle"), Content = row, HorizontalAlignment = HorizontalAlignment.Stretch };
            hit.Click += (s, a) =>
            {
                if (it.TitleId != null) HomeNav.OpenTitle(it.TitleId);
                else HomeNav.OpenTmdb(it.MediaType, it.TmdbId);
            };
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(hit, "Number " + e.Rank + ": " + it.Title + ", " + label);
            focus.Reg("top:" + e.Rank, hit);
            return hit;
        }

        // ---- what everyone here watches, what just arrived ----

        void BuildWatching(NewHotData data)
        {
            content.Children.Add(Head("Everyone here is watching", "Most played on this server this week"));
            var stack = HomeBlocks.RowStack();
            foreach (var w in data.Watching)
            {
                var item = CardItem.Poster(w.Card);
                var card = new PosterCard { Title = item.Title, Meta = w.People + (w.People == 1 ? " person" : " people"), ImageUrl = item.ImageUrl, Bg = item.Bg };
                var id = w.Card.Id;
                card.Click += (s, e) => Chips.OpenTitle(id);
                stack.Children.Add(card);
            }
            content.Children.Add(HomeBlocks.Scroller(stack));
        }

        void BuildArrived(NewHotData data)
        {
            content.Children.Add(Head("Just arrived", "New in your library this week"));
            var stack = HomeBlocks.RowStack();
            foreach (var a in data.Arrived)
            {
                var item = CardItem.Landscape(a.Card);
                var card = new LandscapeCard { Title = item.Title, Meta = string.IsNullOrWhiteSpace(a.Tag) ? item.Meta : a.Tag, ImageUrl = item.ImageUrl, Bg = item.Bg };
                var id = a.Card.Id;
                card.Click += (s, e) => Chips.OpenTitle(id);
                stack.Children.Add(card);
            }
            content.Children.Add(HomeBlocks.Scroller(stack));
        }

        // ---- Top 10 (one service's own chart) ----

        void BuildTopTen()
        {
            if (vm.Charts == null)
            {
                content.Children.Add(vm.ChartsError != null ? Problem(vm.ChartsError, () => _ = vm.RefreshAsync()) : Busy());
                return;
            }
            var filled = NewHotLogic.Filled(vm.Charts);
            if (filled.Count == 0)
            {
                content.Children.Add(RequestUi.Note("No charts yet. An admin can turn them on in Admin > Top 10 charts."));
                return;
            }
            var services = NewHotLogic.Services(filled);
            if (service == null || services.All(s => s.Key != service)) service = services[0].Key;
            var row = new StackPanel();
            foreach (var s in services)
                row.Children.Add(Chips.Make(s.Key, s.Value, s.Key == service, (x, e) => { service = (string)((FrameworkElement)x).Tag; Render(); }));
            foreach (var b in row.Children.OfType<Windows.UI.Xaml.Controls.Primitives.ToggleButton>()) focus.Reg("svc:" + (string)b.Tag, b);
            content.Children.Add(Chips.Scroller(row));

            var ofService = NewHotLogic.OfService(filled, service);
            if (ofService.Count > 1)
            {
                var kind = new StackPanel();
                kind.Children.Add(Chips.Make("shows", "Shows", !films, (x, e) => { films = false; Render(); }));
                kind.Children.Add(Chips.Make("films", "Films", films, (x, e) => { films = true; Render(); }));
                foreach (var b in kind.Children.OfType<Windows.UI.Xaml.Controls.Primitives.ToggleButton>()) focus.Reg("kind:" + (string)b.Tag, b);
                content.Children.Add(Chips.Scroller(kind));
            }
            var chart = NewHotLogic.Pick(ofService, films);
            content.Children.Add(HomeBlocks.ChartRow(chart, null));
            if (chart.Related.Count > 0) content.Children.Add(Related(chart));
        }

        UIElement Related(Chart chart)
        {
            var section = new SectionRow { Title = NewHotLogic.RelatedTitle(chart) };
            var stack = HomeBlocks.RowStack();
            foreach (var it in chart.Related.Where(r => r.TitleId != null))
            {
                var id = it.TitleId;
                var card = new LandscapeCard { Title = it.Title, ImageUrl = RequestUi.Img(it.Backdrop ?? it.Poster, 640), Bg = "#17181E" };
                card.Click += (s, e) => HomeNav.OpenTitle(id);
                stack.Children.Add(card);
            }
            section.Content = HomeBlocks.Scroller(stack);
            return section;
        }

        // ---- Requested ----

        void BuildRequested()
        {
            var list = vm.Requests;
            if (list == null) { content.Children.Add(Busy()); return; }
            if (list.Count == 0)
            {
                content.Children.Add(RequestUi.Note("Nothing requested yet. Find something in the Top 10 and press Request: Tachyon tells you when it's ready."));
                return;
            }
            var stack = new StackPanel { Spacing = 20 };
            foreach (var r in list) stack.Children.Add(RequestUi.RequestLine(r, id => ShellPage.Current?.Go(RouteTable.Player, id)));
            content.Children.Add(stack);
        }
    }
}
