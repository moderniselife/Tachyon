using System;
using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Services;
using Windows.UI.Core;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Controls.Primitives;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.Home
{
    /// <summary>
    /// Home, ported from Android's HomeScreen.kt (TV): the billboard with Play and More info and the chips (Shows, Movies,
    /// Categories), then the rows in the server's order with one Top 10, the mood tiles and the weekend band where the
    /// server puts them. Cards report what they showed (impressions). Kept alive when you open a title, so Back returns
    /// to where you were; it refreshes quietly each time it comes back.
    /// </summary>
    public sealed partial class HomePage : Page
    {
        const double Gutter = 96;
        const double RowGap = 44;
        const double BillboardOverlap = 96; // the first row tucks this far under the billboard

        readonly HomeVm vm = new HomeVm(AppSession.Api);
        string rendered;
        bool focusedOnce;
        ContentPresenter chipsHost;

        public HomePage()
        {
            InitializeComponent();
            vm.PropertyChanged += OnVmChanged;
            Failure.Retry += (s, e) => _ = vm.RefreshAsync();
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            ImpressionTracker.Start();
            _ = vm.RefreshAsync();
        }

        void OnVmChanged(object sender, PropertyChangedEventArgs e)
        {
            // the view model works off the UI thread
            var _ = Dispatcher.RunAsync(CoreDispatcherPriority.Normal, () =>
            {
                if (e.PropertyName == nameof(HomeVm.Libraries)) { UpdateChips(); return; }
                UpdateState();
            });
        }

        void UpdateState()
        {
            switch (vm.State)
            {
                case HomeLoad.Loading when vm.Data == null:
                    Busy.Visibility = Visibility.Visible;
                    Failure.Visibility = Visibility.Collapsed;
                    break;
                case HomeLoad.Failed:
                    Busy.Visibility = Visibility.Collapsed;
                    Scroller.Visibility = Visibility.Collapsed;
                    Failure.Message = vm.Error ?? "Something went wrong.";
                    Failure.Visibility = Visibility.Visible;
                    Failure.FocusRetry();
                    break;
                case HomeLoad.Ready:
                    Busy.Visibility = Visibility.Collapsed;
                    Failure.Visibility = Visibility.Collapsed;
                    Scroller.Visibility = Visibility.Visible;
                    var key = TachyonJson.Serialize(vm.Data);
                    if (key != rendered) { rendered = key; Build(vm.Data); }
                    break;
            }
        }

        // ---- the page ----

        void Build(HomeData data)
        {
            Blocks.Children.Clear();
            chipsHost = null;
            var hero = data.Hero;
            Button firstFocus = null;
            ShellPage_SetAmbient(hero?.Art);

            if (hero != null)
            {
                var billboard = Billboard(hero, out firstFocus);
                // the first row tucks under the billboard's bottom edge (and cancels the gap before it)
                billboard.Margin = new Thickness(0, 0, 0, -(BillboardOverlap + RowGap));
                Blocks.Children.Add(billboard);
            }
            else
            {
                Blocks.Children.Add(new Border { Height = 8 });
                Blocks.Children.Add(Chips(new Thickness(Gutter, 0, Gutter, 0), HorizontalAlignment.Left));
            }

            var plan = HomeLayout.Plan(data);
            if (hero == null && plan.Count == 0)
            {
                Blocks.Children.Add(new TextBlock
                {
                    Text = "Nothing here yet. Add a library on your server.", Margin = new Thickness(Gutter, 0, Gutter, 0),
                    FontSize = 28, Foreground = (Brush)Application.Current.Resources["Ink2Brush"],
                });
            }
            foreach (var block in plan)
            {
                switch (block.Kind)
                {
                    case HomeBlockKind.Row: Blocks.Children.Add(HomeBlocks.Row(block)); break;
                    case HomeBlockKind.Chart: Blocks.Children.Add(HomeBlocks.ChartRow(block.Chart, () => SeeAllCharts(block.Chart))); break;
                    case HomeBlockKind.Moods: Blocks.Children.Add(HomeBlocks.MoodsRow(block.Moods)); break;
                    case HomeBlockKind.Band: Blocks.Children.Add(HomeBlocks.BandView(block.Band)); break;
                }
            }

            if (!focusedOnce)
            {
                focusedOnce = true;
                var target = firstFocus;
                RoutedEventHandler once = null;
                once = (s, e) =>
                {
                    Loaded -= once;
                    FocusFirst(target);
                };
                if (IsLoaded) FocusFirst(target); else Loaded += once;
            }
        }

        void FocusFirst(Button hero)
        {
            // gamepad focus: the billboard's button, else the first card
            if (hero != null) { hero.Focus(FocusState.Programmatic); return; }
            var next = FocusManager_FindFirst();
            next?.Focus(FocusState.Programmatic);
        }

        Control FocusManager_FindFirst()
            => FocusManager.FindFirstFocusableElement(Blocks) as Control;

        void ShellPage_SetAmbient(Art art) => Tachyon.XboxNative.Shell.ShellPage.Current?.SetAmbient(HomeNav.Backdrop(art, 960));

        /// <summary>New & Hot on the Top 10 tab, at this chart's service and kind: "top|service|films".</summary>
        static void SeeAllCharts(Chart chart) =>
            Tachyon.XboxNative.Shell.ShellPage.Current?.GoTop(Tachyon.XboxNative.Shell.RouteTable.NewHot,
                "top|" + (chart.Service ?? chart.Id) + "|" + (chart.Id.EndsWith("-films", System.StringComparison.Ordinal) ? "films" : "shows"));

        // ---- the billboard ----

        FrameworkElement Billboard(Hero hero, out Button playButton)
        {
            var screen = Window.Current.Bounds.Height;
            var height = Math.Max(600, screen * 0.62);
            var ground = Windows.UI.Color.FromArgb(255, 0x0B, 0x0C, 0x10);

            var root = new Grid { Height = height };

            // the art fades into the page's own wash below it, with a scrim behind the text
            var art = new ArtBox { ImageUrl = HomeNav.Backdrop(hero.Art), Bg = hero.Art?.Bg, Title = "", DecodeWidth = 1920, IsHitTestVisible = false };
            root.Children.Add(art);
            var side = new LinearGradientBrush { StartPoint = new Windows.Foundation.Point(0, 0), EndPoint = new Windows.Foundation.Point(0.94, 0) };
            side.GradientStops.Add(new GradientStop { Color = Windows.UI.Color.FromArgb(0xC7, ground.R, ground.G, ground.B), Offset = 0 });
            side.GradientStops.Add(new GradientStop { Color = Windows.UI.Color.FromArgb(0, ground.R, ground.G, ground.B), Offset = 1 });
            root.Children.Add(new Border { Background = side, IsHitTestVisible = false });
            var down = new LinearGradientBrush { StartPoint = new Windows.Foundation.Point(0, 0), EndPoint = new Windows.Foundation.Point(0, 1) };
            down.GradientStops.Add(new GradientStop { Color = Windows.UI.Color.FromArgb(0, ground.R, ground.G, ground.B), Offset = 0.45 });
            down.GradientStops.Add(new GradientStop { Color = Windows.UI.Color.FromArgb(0x99, ground.R, ground.G, ground.B), Offset = 0.8 });
            down.GradientStops.Add(new GradientStop { Color = Windows.UI.Color.FromArgb(0xEB, ground.R, ground.G, ground.B), Offset = 1 });
            root.Children.Add(new Border { Background = down, IsHitTestVisible = false });

            var column = new StackPanel
            {
                Spacing = 20, VerticalAlignment = VerticalAlignment.Bottom, HorizontalAlignment = HorizontalAlignment.Left,
                Margin = new Thickness(Gutter, 0, 0, 144 - 0), MaxWidth = 1150,
            };
            var badge = (HomeBadge(hero.Badge));
            if (badge != null) column.Children.Add(badge);
            column.Children.Add(new TextBlock
            {
                Text = hero.Title, Style = (Style)Application.Current.Resources["HeroTitleStyle"], FontSize = 112, LineHeight = 116,
                Foreground = (Brush)Application.Current.Resources["InkBrush"], MaxLines = 2, TextWrapping = TextWrapping.WrapWholeWords, TextTrimming = TextTrimming.CharacterEllipsis,
            });
            var meta = HomeLayout.MetaLine(hero);
            if (meta.Length > 0)
                column.Children.Add(new TextBlock { Text = meta, FontSize = 28, Foreground = (Brush)Application.Current.Resources["Ink2Brush"] });
            if (!string.IsNullOrWhiteSpace(hero.Overview))
                column.Children.Add(new TextBlock
                {
                    Text = hero.Overview, FontSize = 30, LineHeight = 42, MaxLines = 3, TextWrapping = TextWrapping.WrapWholeWords,
                    TextTrimming = TextTrimming.CharacterEllipsis, Foreground = (Brush)Application.Current.Resources["Ink2Brush"],
                });

            var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 24, Margin = new Thickness(0, 12, 0, 0) };
            var play = new Button { Style = (Style)Application.Current.Resources["PrimaryButtonStyle"], Content = HomeLayout.ResumeLine(hero) };
            var target = HomeLayout.PlayTarget(hero);
            play.Click += (s, e) => { if (target != null) HomeNav.Play(target); else HomeNav.OpenTitle(hero.Id); };
            var more = new Button { Style = (Style)Application.Current.Resources["TButtonStyle"], Content = "More info" };
            more.Click += (s, e) => HomeNav.OpenTitle(hero.Id);
            buttons.Children.Add(play);
            buttons.Children.Add(more);
            column.Children.Add(buttons);
            root.Children.Add(column);

            // the chips sit top right, over the art
            chipsHost = new ContentPresenter { HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(0, 48, Gutter, 0) };
            chipsHost.Content = ChipRow();
            root.Children.Add(chipsHost);

            playButton = play;
            return root;
        }

        static FrameworkElement HomeBadge(string badge)
        {
            var colour = Tachyon.Core.Design.Palette.Badge(badge);
            var label = Tachyon.Core.Design.Palette.BadgeLabel(badge);
            if (!colour.HasValue || label == null) return null;
            var c = colour.Value;
            return new Border
            {
                HorizontalAlignment = HorizontalAlignment.Left, CornerRadius = new CornerRadius(24), Padding = new Thickness(20, 6, 20, 8),
                Background = new SolidColorBrush(Windows.UI.Color.FromArgb(0x4D, (byte)(c >> 16), (byte)(c >> 8), (byte)c)),
                Child = new TextBlock { Text = label, FontSize = 24, FontWeight = Windows.UI.Text.FontWeights.SemiBold, Foreground = (Brush)Application.Current.Resources["InkBrush"] },
            };
        }

        // ---- the chips: Shows, Movies, Categories (a TV leaves out All: Home is where it is) ----

        FrameworkElement Chips(Thickness margin, HorizontalAlignment align)
        {
            chipsHost = new ContentPresenter { Margin = margin, HorizontalAlignment = align, Content = ChipRow() };
            return chipsHost;
        }

        void UpdateChips()
        {
            if (chipsHost != null) chipsHost.Content = ChipRow();
        }

        FrameworkElement ChipRow()
        {
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
            var shows = vm.ShowsLibrary;
            var movies = vm.MoviesLibrary;
            if (shows != null) row.Children.Add(Chip("Shows", false, () => HomeNav.OpenLibrary(shows.Id)));
            if (movies != null) row.Children.Add(Chip("Movies", false, () => HomeNav.OpenLibrary(movies.Id)));
            row.Children.Add(Chip("Categories", true, OpenCategories));
            return new GlassPanel { CornerRadius = new CornerRadius(40), Padding = new Thickness(8), Content = row };
        }

        static ToggleButton Chip(string label, bool chevron, Action click)
        {
            var content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            content.Children.Add(new TextBlock { Text = label, VerticalAlignment = VerticalAlignment.Center });
            if (chevron) content.Children.Add(new TIcon { Glyph = "Down", Size = 26, VerticalAlignment = VerticalAlignment.Center });
            var chip = new ToggleButton { Style = (Style)Application.Current.Resources["ChipStyle"], Content = content, IsChecked = false };
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(chip, label);
            chip.Click += (s, e) => { chip.IsChecked = false; click(); };
            return chip;
        }

        async void OpenCategories()
        {
            string pick = null;
            await CategorySheet.ShowAsync(id => pick = id);
            if (pick != null) HomeNav.OpenCategory(pick);
        }
    }
}
