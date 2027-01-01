using Tachyon.XboxNative.Shell;
using Tachyon.XboxNative.Titles;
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
    /// Home, ported from Android's HomeScreen.kt (TV): the billboard with Play, More info and Categories (Shows and Movies are in the
    /// top bar), then the rows in the server's order with one Top 10, the mood tiles and the weekend band where the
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

        public HomePage()
        {
            InitializeComponent();
            vm.PropertyChanged += OnVmChanged;
            Failure.Retry += (s, e) => _ = vm.RefreshAsync();
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            ImpressionTracker.Start();
            AskTune();
            _ = vm.RefreshAsync();
            Player.PlayerPage.PlaceSaved += OnPlaceSaved;
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            Player.PlayerPage.PlaceSaved -= OnPlaceSaved;
        }

        // a play session ended after Home came back: Continue watching asks again
        void OnPlaceSaved() => _ = vm.RefreshAsync();

        void OnVmChanged(object sender, PropertyChangedEventArgs e)
        {
            // the view model works off the UI thread
            var _ = Dispatcher.RunAsync(CoreDispatcherPriority.Normal, () =>
            {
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

        // the occasional "rate a few titles" card; asked once per profile while the app runs
        readonly StackPanel promptHost = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12, Margin = new Thickness(Gutter, 0, Gutter, 0) };
        string promptAsked;

        async void AskTune()
        {
            var profile = AppSession.Store.Current.Profile?.Name ?? "";
            if (profile == promptAsked) return;
            promptAsked = profile;
            promptHost.Children.Clear();
            promptHost.Visibility = Visibility.Collapsed;
            try
            {
                if (!await AppSession.Api.TunePromptAsync()) return;
                await AppSession.Api.TunePromptActionAsync("shown");
            }
            catch (Exception)
            {
                return; // an older server has no prompt
            }
            void Hide() => promptHost.Visibility = Visibility.Collapsed;
            promptHost.Children.Add(new TextBlock { Text = "Help Tachyon pick better: rate a few titles", FontSize = 28, VerticalAlignment = VerticalAlignment.Center, Foreground = (Brush)Application.Current.Resources["InkBrush"] });
            promptHost.Children.Add(Parts.Secondary("Rate titles", (s, e) => { Hide(); ShellPage.Current.Go(RouteTable.Tune); }));
            promptHost.Children.Add(Parts.Secondary("Not now", (s, e) => Hide()));
            promptHost.Children.Add(Parts.Secondary("Don't ask again", async (s, e) =>
            {
                Hide();
                try { await AppSession.Api.TunePromptActionAsync("never"); }
                catch (Exception) { /* asked again in two weeks at the earliest */ }
            }));
            promptHost.Visibility = Visibility.Visible;
        }

        void Build(HomeData data)
        {
            Blocks.Children.Clear();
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
                // under the bar, which Home runs up behind
                var categories = CategoriesButton();
                categories.Margin = new Thickness(Gutter, 152, Gutter, 0);
                categories.HorizontalAlignment = HorizontalAlignment.Left;
                Blocks.Children.Add(categories);
                firstFocus = categories;
            }

            Blocks.Children.Add(promptHost);
            Blocks.Children.Add(WhatToWatchCard());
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
            var height = Math.Max(720, screen * 0.74);

            var root = new Grid { Height = height };
            CalmScrollView.SetWhole(root, true);   // back up on Play, all of the billboard shows

            // the art fades into the page's own wash below it, darker behind the words
            var art = new FadingArt();
            art.SetArt(HomeNav.Backdrop(hero.Art));
            root.Children.Add(art);

            var column = new StackPanel
            {
                Spacing = 20, VerticalAlignment = VerticalAlignment.Bottom, HorizontalAlignment = HorizontalAlignment.Left,
                Margin = new Thickness(Gutter, 0, 0, 144 - 0), MaxWidth = 1150,
            };
            // a long name gets two smaller lines instead of pushing the top one off the screen
            var longTitle = (hero.Title ?? "").Length > 20;
            var badge = (HomeBadge(hero.Badge));
            if (badge != null) column.Children.Add(badge);
            column.Children.Add(new TextBlock
            {
                Text = hero.Title, Style = (Style)Application.Current.Resources["HeroTitleStyle"], FontSize = longTitle ? 76 : 104, LineHeight = longTitle ? 82 : 108,
                Foreground = (Brush)Application.Current.Resources["InkBrush"], MaxLines = 2, TextWrapping = TextWrapping.WrapWholeWords, TextTrimming = TextTrimming.CharacterEllipsis,
            });
            var meta = HomeLayout.MetaLine(hero);
            if (meta.Length > 0)
                column.Children.Add(new TextBlock { Text = meta, FontSize = 28, Foreground = (Brush)Application.Current.Resources["Ink2Brush"] });
            if (!string.IsNullOrWhiteSpace(hero.Overview))
                column.Children.Add(new TextBlock
                {
                    Text = hero.Overview, FontSize = 28, LineHeight = 38, MaxLines = longTitle ? 2 : 3, TextWrapping = TextWrapping.WrapWholeWords,
                    TextTrimming = TextTrimming.CharacterEllipsis, Foreground = (Brush)Application.Current.Resources["Ink2Brush"],
                });

            var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 24, Margin = new Thickness(0, 8, 0, 0) };
            var play = new Button { Style = (Style)Application.Current.Resources["PrimaryButtonStyle"], Content = HomeLayout.ResumeLine(hero) };
            var target = HomeLayout.PlayTarget(hero);
            play.Click += (s, e) => { if (target != null) HomeNav.Play(target); else HomeNav.OpenTitle(hero.Id); };
            var more = new Button { Style = (Style)Application.Current.Resources["TButtonStyle"], Content = "More info" };
            more.Click += (s, e) => HomeNav.OpenTitle(hero.Id);
            buttons.Children.Add(play);
            buttons.Children.Add(more);
            buttons.Children.Add(CategoriesButton());
            column.Children.Add(buttons);
            root.Children.Add(column);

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

        /// <summary>"Not sure what to watch?": a card that opens a few questions and a pick.</summary>
        static Button WhatToWatchCard()
        {
            var text = new StackPanel { Spacing = 4 };
            text.Children.Add(new TextBlock
            {
                Text = Tachyon.Core.WhatToWatchLogic.Title, FontSize = 34, FontWeight = Windows.UI.Text.FontWeights.SemiBold,
                Foreground = (Brush)Application.Current.Resources["InkBrush"],
            });
            text.Children.Add(new TextBlock
            {
                Text = Tachyon.Core.WhatToWatchLogic.Subtitle, FontSize = 24, TextWrapping = TextWrapping.WrapWholeWords,
                Foreground = (Brush)Application.Current.Resources["Ink2Brush"],
            });
            var b = new Button
            {
                Style = (Style)Application.Current.Resources["CardButtonStyle"],
                Content = new Border
                {
                    Background = (Brush)Application.Current.Resources["SurfaceBrush"], CornerRadius = new CornerRadius(18),
                    Padding = new Thickness(28, 18, 28, 20), Child = text,
                },
                Margin = new Thickness(Gutter, 8, Gutter, 8), HorizontalAlignment = HorizontalAlignment.Left,
            };
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(b, Tachyon.Core.WhatToWatchLogic.Title);
            b.Click += (s, e) => ShellPage.Current?.Go(RouteTable.WhatToWatch);
            return b;
        }

        Button CategoriesButton()
        {
            var content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            content.Children.Add(new TextBlock { Text = "Categories", VerticalAlignment = VerticalAlignment.Center });
            content.Children.Add(new TIcon { Glyph = "Down", Size = 26, VerticalAlignment = VerticalAlignment.Center });
            var b = new Button { Style = (Style)Application.Current.Resources["TButtonStyle"], Content = content };
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(b, "Categories");
            b.Click += (s, e) => OpenCategories();
            return b;
        }

        async void OpenCategories()
        {
            string pick = null;
            await CategorySheet.ShowAsync(id => pick = id);
            if (pick != null) HomeNav.OpenCategory(pick);
        }
    }
}
