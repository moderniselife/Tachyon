using System;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Services;
using Windows.UI.Core;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Controls.Primitives;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.Home
{
    /// <summary>
    /// One category's page (the navigation parameter is the category id). Picking All / Shows / Movies, a narrowing chip or
    /// a sort loads the page again and keeps the focus on what was picked.
    /// </summary>
    public sealed partial class CategoryBrowsePage : Page
    {
        const double Gap = 32; // between posters; 36 between lines

        CategoryVm vm;
        string focusTag;
        ToggleButton firstChip;

        public CategoryBrowsePage()
        {
            InitializeComponent();
            Failure.Retry += (s, e) => _ = vm?.RefreshAsync();
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            var id = e.Parameter as string ?? "";
            if (vm != null && vm.Id == id) return;
            vm = new CategoryVm(AppSession.Api, id);
            vm.PropertyChanged += OnVmChanged;
            vm.AskedChanged += () => { var _ = Dispatcher.RunAsync(CoreDispatcherPriority.Normal, Render); };
            _ = vm.RefreshAsync();
        }

        void OnVmChanged(object sender, PropertyChangedEventArgs e)
        {
            // Page and More change together with the state; draw when the state, the page or the cards change
            if (e.PropertyName != nameof(CategoryVm.State) && e.PropertyName != nameof(CategoryVm.Page) && e.PropertyName != nameof(CategoryVm.More)
                && e.PropertyName != nameof(CategoryVm.LoadingMore)) return;
            var _ = Dispatcher.RunAsync(CoreDispatcherPriority.Normal, Render);
        }

        void Render()
        {
            switch (vm.State)
            {
                case HomeLoad.Loading when vm.Page == null:
                    Busy.Visibility = Visibility.Visible;
                    Failure.Visibility = Visibility.Collapsed;
                    return;
                case HomeLoad.Failed:
                    Busy.Visibility = Visibility.Collapsed;
                    Scroller.Visibility = Visibility.Collapsed;
                    Failure.Message = vm.Error ?? "Something went wrong.";
                    Failure.Visibility = Visibility.Visible;
                    Failure.FocusRetry();
                    return;
            }
            if (vm.Page == null) return;
            Busy.Visibility = Visibility.Collapsed;
            Failure.Visibility = Visibility.Collapsed;
            Scroller.Visibility = Visibility.Visible;
            Build(vm.Page);
            Restore();
        }

        static Brush Res(string key) => (Brush)Application.Current.Resources[key];
        static Style Sty(string key) => (Style)Application.Current.Resources[key];
        static Brush Faint(byte alpha) => new SolidColorBrush(Windows.UI.Color.FromArgb(alpha, 0xF2, 0xF3, 0xF5));

        void Build(CategoryPage p)
        {
            Body.Children.Clear();
            firstChip = null;
            var items = vm.Items;
            Tachyon.XboxNative.Shell.ShellPage.Current?.SetAmbient(
                HomeNav.Backdrop(items.Select(c => c.Art).FirstOrDefault(a => a != null && a.Backdrop != null), 960));

            Body.Children.Add(new TextBlock
            {
                Text = p.Name, FontSize = 96, FontWeight = Windows.UI.Text.FontWeights.Bold, CharacterSpacing = -30, Foreground = Res("InkBrush"),
                TextWrapping = TextWrapping.WrapWholeWords,
            });
            Body.Children.Add(new TextBlock
            {
                Text = CategoryText.PageLine(p), FontSize = 34, LineHeight = 48, Foreground = Faint(0xBF), TextWrapping = TextWrapping.WrapWholeWords, MaxWidth = 1500,
            });

            // All / Shows / Movies on the left, the sort on the right
            var bar = new Grid();
            bar.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            bar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var kinds = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
            if (p.Only == null)
            {
                foreach (var (key, label) in new[] { ("all", "All"), ("shows", "Shows"), ("movies", "Movies") })
                {
                    var k = key;
                    var chip = new ToggleButton { Style = Sty("ChipStyle"), Content = label, IsChecked = vm.Kind == k, Tag = "kind:" + k };
                    chip.Click += (s, e) => { focusTag = "kind:" + k; _ = vm.PickKindAsync(k); };
                    kinds.Children.Add(chip);
                    if (firstChip == null) firstChip = chip;
                }
            }
            bar.Children.Add(kinds);
            var sort = SortButton();
            Grid.SetColumn(sort, 1);
            bar.Children.Add(sort);
            Body.Children.Add(bar);

            if (p.Narrow.Count > 0)
            {
                Body.Children.Add(new TextBlock { Text = "Narrow it down", FontSize = 26, FontWeight = Windows.UI.Text.FontWeights.SemiBold, Foreground = Faint(0x9E) });
                var flow = new FlowPanel { HorizontalGap = 16, VerticalGap = 16 };
                foreach (var n in p.Narrow)
                {
                    var id = n.Id;
                    var on = vm.Chip == id;
                    var chip = new ToggleButton { Style = Sty("ChipStyle"), Content = n.Name, IsChecked = on, Tag = "chip:" + id, FontSize = 27 };
                    chip.Click += (s, e) => { focusTag = "chip:" + id; _ = vm.PickChipAsync(id); };
                    flow.Children.Add(chip);
                    if (firstChip == null) firstChip = chip;
                }
                Body.Children.Add(flow);
            }

            Body.Children.Add(new TextBlock { Text = "In your library", Style = Sty("RowTitleStyle"), FontSize = 44, Foreground = Res("InkBrush"), Margin = new Thickness(0, 16, 0, 0) });
            if (items.Count == 0)
                Body.Children.Add(new TextBlock { Text = "Nothing in your library fits" + (vm.Chip == null ? "" : " with that filter") + " yet.", FontSize = 30, Foreground = Res("Ink2Brush") });

            // the poster carries the name; under it just "Series · 2024"
            var grid = new FlowPanel { HorizontalGap = Gap, VerticalGap = 36 };
            foreach (var c in items) grid.Children.Add(Cell(c));
            Body.Children.Add(grid);

            if (vm.Cursor != null)
            {
                var more = new Button { Style = Sty("TButtonStyle"), Content = vm.MoreLabel, HorizontalAlignment = HorizontalAlignment.Center, Tag = "more", IsEnabled = !vm.LoadingMore };
                more.Click += (s, e) => { focusTag = "more"; _ = vm.LoadMoreAsync(); };
                Body.Children.Add(more);
            }

            if (p.ToRequest.Count > 0) Body.Children.Add(Requests(p));
        }

        Button SortButton()
        {
            var content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            content.Children.Add(new TextBlock { Text = CategorySorts.Label(vm.Sort), VerticalAlignment = VerticalAlignment.Center });
            content.Children.Add(new TIcon { Glyph = "Down", Size = 28, VerticalAlignment = VerticalAlignment.Center });
            var button = new Button { Style = Sty("TextButtonStyle"), Content = content, Tag = "sort" };
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(button, "Sort: " + CategorySorts.Label(vm.Sort));
            var menu = new MenuFlyout();
            foreach (var kv in CategorySorts.All)
            {
                var key = kv.Key;
                var item = new ToggleMenuFlyoutItem { Text = kv.Value, IsChecked = vm.Sort == key };
                item.Click += (s, e) => { focusTag = "sort"; _ = vm.PickSortAsync(key); };
                menu.Items.Add(item);
            }
            button.Flyout = menu;
            return button;
        }

        static FrameworkElement Cell(TitleCard c)
        {
            var art = new ArtBox { ImageUrl = HomeNav.Poster(c.Art), Bg = c.Art?.Bg, Title = c.Title, TitleSize = 28 };
            var face = new Grid();
            face.Children.Add(art);
            RoundedClip.Apply(face, 14);
            var hit = new Button { Style = Sty("CardButtonStyle"), Width = 224, Height = 336, Padding = new Thickness(0), Content = face };
            var line = CategoryText.KindYear(c);
            hit.Click += (s, e) => HomeNav.Open(c);
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(hit, string.IsNullOrEmpty(line) ? c.Title : c.Title + ", " + line);
            var stack = new StackPanel { Spacing = 12, Width = 224 };
            stack.Children.Add(hit);
            stack.Children.Add(new TextBlock { Text = line, FontSize = 24, Foreground = Faint(0xAD), TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis });
            return stack;
        }

        /// <summary>"Not on the server yet": popular in this category, with a Request button under each.</summary>
        FrameworkElement Requests(CategoryPage p)
        {
            var section = new StackPanel { Spacing = 20, Margin = new Thickness(0, 24, 0, 0) };
            section.Children.Add(new TextBlock { Text = "Not on the server yet", Style = Sty("RowTitleStyle"), FontSize = 44, Foreground = Res("InkBrush") });
            section.Children.Add(new TextBlock { Text = "Popular in this category: ask and it arrives on its own", FontSize = 25, Foreground = Faint(0xA6) });
            var scroller = new ScrollViewer { Style = Sty("RowScrollerStyle") };
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 24, Padding = new Thickness(0, 24, 0, 24) };
            foreach (var r in p.ToRequest)
            {
                var done = vm.IsAsked(r);
                var card = HomeBlocks.RequestPoster(r, done ? "Requested" : "Request");
                var ask = new Button { Style = Sty("TButtonStyle"), HorizontalAlignment = HorizontalAlignment.Left, MinHeight = 56, Padding = new Thickness(28, 0, 28, 0), FontSize = 24, IsEnabled = !done };
                var content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
                content.Children.Add(new TIcon { Glyph = done ? "Check" : "Plus", Size = 26, VerticalAlignment = VerticalAlignment.Center });
                content.Children.Add(new TextBlock { Text = done ? "Requested" : "Request", VerticalAlignment = VerticalAlignment.Center });
                ask.Content = content;
                var key = "ask:" + CategoryVm.RequestKey(r);
                ask.Tag = key;
                var suggestion = r;
                ask.Click += async (s, e) =>
                {
                    focusTag = key;
                    if (!await vm.RequestAsync(suggestion)) await TDialog.ConfirmAsync("Couldn't send the request", "Tachyon couldn't send that request. Check the connection and try again.", "OK", "Close");
                };
                card.Children.Add(ask);
                row.Children.Add(card);
            }
            scroller.Content = row;
            section.Children.Add(scroller);
            return section;
        }

        // ---- focus ----

        /// <summary>After the page is drawn again, the focus goes back to the control that was used (or the first chip).</summary>
        void Restore()
        {
            var tag = focusTag;
            focusTag = null;
            var first = firstChip;
            var firstTime = !firstFocused;
            firstFocused = true;
            if (tag == null && !firstTime) return;
            // once the new controls have been laid out
            var _ = Dispatcher.RunAsync(CoreDispatcherPriority.Low, () =>
            {
                Control target = tag != null ? Find(Body, tag) : first;
                if (target == null) target = first;
                if (target != null && target.IsEnabled) target.Focus(FocusState.Programmatic);
            });
        }

        bool firstFocused;

        static Control Find(DependencyObject root, string tag)
        {
            var n = VisualTreeHelper.GetChildrenCount(root);
            for (var i = 0; i < n; i++)
            {
                var child = VisualTreeHelper.GetChild(root, i);
                if (child is Control c && c.Tag as string == tag) return c;
                var found = Find(child, tag);
                if (found != null) return found;
            }
            return null;
        }
    }
}
