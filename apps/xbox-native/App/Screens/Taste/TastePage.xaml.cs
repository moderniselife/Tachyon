using System;
using System.Collections.Generic;
using System.Collections.Specialized;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Automation;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.TasteScreens
{
    /// <summary>
    /// The taste onboarding, asked once per profile, and "Your taste" in Settings (TasteScreen in Android's
    /// TasteScreens.kt, TasteView.swift). Parameter <see cref="SearchRoutes.TasteEdit"/> opens it at the genres to change
    /// the picks; nothing starts the first-run set-up by itself: the shell asks <see cref="TasteGate"/> and opens this page.
    /// Plex linking, which Android offers after the welcome, is in Settings.
    /// </summary>
    public sealed partial class TastePage : Page
    {
        TasteVm vm;
        bool editing;
        readonly Dictionary<string, Action<Feel>> genreTiles = new Dictionary<string, Action<Feel>>();
        readonly Dictionary<string, Action<bool>> titleTiles = new Dictionary<string, Action<bool>>();
        bool genresBuilt;

        public TastePage()
        {
            InitializeComponent();
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            editing = e.Parameter as string == SearchRoutes.TasteEdit;
            Detach();
            vm = new TasteVm(AppSession.Api);
            vm.PropertyChanged += OnVm;
            vm.Candidates.CollectionChanged += OnCandidates;
            vm.Picked.CollectionChanged += (s, a) => { RenderBar(); SyncTitleTiles(); };
            genresBuilt = false;
            var name = AppSession.Store.Current.Profile?.Name;
            if (string.IsNullOrWhiteSpace(name)) name = "you";
            WelcomeFor.Text = "Setting up " + name + "'s profile";
            WelcomeHead.Text = "Tell us what you love, " + name + ".";
            DoneHead.Text = "You're set, " + name + ".";
            GenreSkip.Visibility = TitlesSkip.Visibility = editing ? Visibility.Collapsed : Visibility.Visible;
            ShowStep();
            ShowsChip.IsChecked = true;
            MoviesChip.IsChecked = false;
            _ = vm.StartAsync(editing);
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e) => Detach();

        void Detach()
        {
            if (vm == null) return;
            vm.PropertyChanged -= OnVm;
            vm.Candidates.CollectionChanged -= OnCandidates;
        }

        // ---- what is shown ----

        void OnVm(object sender, PropertyChangedEventArgs e)
        {
            switch (e.PropertyName)
            {
                case nameof(TasteVm.Step): ShowStep(); break;
                case nameof(TasteVm.Genres): BuildGenres(); break;
                case nameof(TasteVm.Loved):
                case nameof(TasteVm.Avoided):
                case nameof(TasteVm.CanContinueFromGenres):
                case nameof(TasteVm.CanFinish):
                case nameof(TasteVm.Saving):
                    SyncGenreTiles();
                    RenderBar();
                    break;
                case nameof(TasteVm.Kind): ShowsChip.IsChecked = vm.Kind == "show"; MoviesChip.IsChecked = vm.Kind == "movie"; RenderTitlesHead(); break;
                case nameof(TasteVm.CandidatesLoading):
                case nameof(TasteVm.CandidatesError): RenderCandidatesStatus(); break;
                case nameof(TasteVm.Error): if (vm.Error != null) ShowSaveError(); break;
            }
        }

        void ShowStep()
        {
            WelcomePanel.Visibility = vm.Step == TasteStep.Welcome ? Visibility.Visible : Visibility.Collapsed;
            GenreGrid.Visibility = vm.Step == TasteStep.Genres ? Visibility.Visible : Visibility.Collapsed;
            TitleGrid.Visibility = vm.Step == TasteStep.Titles ? Visibility.Visible : Visibility.Collapsed;
            DonePanel.Visibility = vm.Step == TasteStep.Done ? Visibility.Visible : Visibility.Collapsed;
            Bar.Visibility = vm.Step == TasteStep.Genres || vm.Step == TasteStep.Titles ? Visibility.Visible : Visibility.Collapsed;
            if (vm.Step == TasteStep.Titles) RenderTitlesHead();
            RenderBar();
            var idle = Dispatcher.RunIdleAsync(a =>
            {
                switch (vm.Step)
                {
                    case TasteStep.Welcome: StartButton.Focus(FocusState.Programmatic); break;
                    case TasteStep.Genres: FocusFirst(GenreGrid, GenreBack); break;
                    case TasteStep.Titles: FocusFirst(TitleGrid, ShowsChip); break;
                    case TasteStep.Done: OpenDiscover.Focus(FocusState.Programmatic); break;
                }
            });
        }

        static void FocusFirst(GridView grid, Control fallback)
        {
            if (grid.Items.Count > 0 && grid.Items[0] is Control first && first.Focus(FocusState.Programmatic)) return;
            fallback.Focus(FocusState.Programmatic);
        }

        void RenderBar()
        {
            if (vm == null) return;
            BarPosters.Children.Clear();
            if (vm.Step == TasteStep.Genres)
            {
                BarTitle.Text = vm.Loved + " loved" + (vm.Avoided > 0 ? " · " + vm.Avoided + " not for me" : "");
                BarSub.Text = vm.Loved >= TasteVm.MinGenres ? "Nice. Add more or carry on." : "Pick " + (TasteVm.MinGenres - vm.Loved) + " more to carry on";
                BarAction.Content = "Continue";
                BarAction.IsEnabled = vm.CanContinueFromGenres;
            }
            else if (vm.Step == TasteStep.Titles)
            {
                BarTitle.Text = vm.Picked.Count == 1 ? "1 title picked" : vm.Picked.Count + " titles picked";
                BarSub.Text = vm.Picked.Count >= TasteVm.MinTitles ? "Shows and movies count together" : "Pick " + (TasteVm.MinTitles - vm.Picked.Count) + " more. Shows and movies count together";
                BarAction.Content = vm.Saving ? "Saving..." : "Finish";
                BarAction.IsEnabled = vm.CanFinish;
                foreach (var p in vm.Picked.Take(5))
                    BarPosters.Children.Add(new ArtBox { Width = 40, Height = 60, ImageUrl = CardItem.Media(p.Art?.Poster, 120), Bg = p.Art?.Bg, Title = "", DecodeWidth = 120 });
            }
        }

        void RenderTitlesHead() => TitlesHead.Text = vm.Kind == "movie" ? "Movies you've loved" : "Shows you've loved";

        async void ShowSaveError()
        {
            var message = vm.Error;
            vm.Error = null;
            await TDialog.ConfirmAsync("Couldn't save your picks", message, "OK", "Close");
        }

        // ---- the genres ----

        void BuildGenres()
        {
            GenreBusy.Visibility = vm.Genres.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
            if (genresBuilt || vm.Genres.Count == 0) return;
            genresBuilt = true;
            GenreGrid.Items.Clear();
            genreTiles.Clear();
            foreach (var g in vm.Genres) GenreGrid.Items.Add(GenreTile(g));
            SyncGenreTiles();
        }

        void SyncGenreTiles()
        {
            foreach (var kv in genreTiles) kv.Value(vm.FeelAbout(kv.Key));
        }

        UIElement GenreTile(GenreOption g)
        {
            var art = new ArtBox { ImageUrl = CardItem.Media(g.Art, 640), Bg = "#1A1E2A", Title = "", DecodeWidth = 640 };
            var name = new TextBlock
            {
                Text = g.Name,
                FontSize = 30,
                FontWeight = Windows.UI.Text.FontWeights.Bold,
                Foreground = Res<Brush>("InkBrush"),
                HorizontalAlignment = HorizontalAlignment.Left,
                VerticalAlignment = VerticalAlignment.Bottom,
                Margin = new Thickness(20),
            };
            var shade = new Border
            {
                IsHitTestVisible = false,
                Background = new LinearGradientBrush
                {
                    StartPoint = new Windows.Foundation.Point(0, 0.3),
                    EndPoint = new Windows.Foundation.Point(0, 1),
                    GradientStops =
                    {
                        new GradientStop { Color = Windows.UI.Color.FromArgb(0, 7, 8, 13), Offset = 0 },
                        new GradientStop { Color = Windows.UI.Color.FromArgb(0xE0, 7, 8, 13), Offset = 1 },
                    },
                },
            };
            var mark = new Border { Width = 44, Height = 44, CornerRadius = new CornerRadius(22), HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(14), Visibility = Visibility.Collapsed };
            var glyph = new TextBlock { FontSize = 24, FontWeight = Windows.UI.Text.FontWeights.Bold, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
            mark.Child = glyph;
            var ring = new Border { BorderThickness = new Thickness(5), BorderBrush = Res<Brush>("InkBrush"), CornerRadius = new CornerRadius(14), IsHitTestVisible = false, Visibility = Visibility.Collapsed };
            var face = new Grid();
            face.Children.Add(art);
            face.Children.Add(shade);
            face.Children.Add(name);
            face.Children.Add(mark);
            face.Children.Add(ring);
            RoundedClip.Apply(face, 14);
            var button = new Button { Style = Res<Style>("CardButtonStyle"), Width = 330, Height = 206, Margin = new Thickness(0, 0, 24, 24), Content = face };
            button.Click += (s, e) => vm.Tap(g.Id);
            genreTiles[g.Id] = feel =>
            {
                art.Opacity = feel == Feel.Avoid ? 0.35 : 1;
                name.TextDecorations = feel == Feel.Avoid ? Windows.UI.Text.TextDecorations.Strikethrough : Windows.UI.Text.TextDecorations.None;
                name.Foreground = feel == Feel.Avoid ? Res<Brush>("Ink2Brush") : Res<Brush>("InkBrush");
                mark.Visibility = feel == Feel.None ? Visibility.Collapsed : Visibility.Visible;
                mark.Background = feel == Feel.Love ? Res<Brush>("InkBrush") : Res<Brush>("GroundBrush");
                glyph.Text = feel == Feel.Love ? "✓" : "✕";
                glyph.Foreground = feel == Feel.Love ? Res<Brush>("GroundBrush") : new SolidColorBrush(Windows.UI.Color.FromArgb(255, 255, 138, 122));
                ring.Visibility = feel == Feel.Love ? Visibility.Visible : Visibility.Collapsed;
                AutomationProperties.SetName(button, g.Name + (feel == Feel.Love ? ", loved" : feel == Feel.Avoid ? ", not for me" : ""));
            };
            return button;
        }

        // ---- shows and movies to pick ----

        void OnCandidates(object sender, NotifyCollectionChangedEventArgs e)
        {
            if (e.Action == NotifyCollectionChangedAction.Add)
                foreach (TitleCard c in e.NewItems) TitleGrid.Items.Add(TitleTile(c));
            else if (e.Action == NotifyCollectionChangedAction.Reset)
            {
                TitleGrid.Items.Clear();
                titleTiles.Clear();
            }
            RenderCandidatesStatus();
        }

        void RenderCandidatesStatus()
        {
            TitlesBusy.Visibility = vm.CandidatesLoading ? Visibility.Visible : Visibility.Collapsed;
            string message = null;
            if (vm.CandidatesError != null) message = vm.CandidatesError;
            else if (!vm.CandidatesLoading && vm.Candidates.Count == 0)
                message = string.IsNullOrWhiteSpace(vm.Query) ? "Nothing to pick from yet." : "Nothing in your library matches \"" + vm.Query.Trim() + "\".";
            TitlesMessage.Text = message ?? "";
            TitlesMessage.Visibility = message == null ? Visibility.Collapsed : Visibility.Visible;
        }

        void SyncTitleTiles()
        {
            foreach (var kv in titleTiles) kv.Value(vm.IsPicked(kv.Key));
        }

        UIElement TitleTile(TitleCard c)
        {
            var art = new ArtBox { ImageUrl = CardItem.Media(c.Art?.Poster, 400), Bg = c.Art?.Bg, Title = c.Title, TitleSize = 28, DecodeWidth = 400 };
            var mark = new Border { Width = 44, Height = 44, CornerRadius = new CornerRadius(22), Background = Res<Brush>("InkBrush"), HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(12), Visibility = Visibility.Collapsed };
            mark.Child = new TIcon { Glyph = "Check", Size = 28, Foreground = Res<Brush>("GroundBrush"), HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
            var ring = new Border { BorderThickness = new Thickness(5), BorderBrush = Res<Brush>("InkBrush"), CornerRadius = new CornerRadius(14), IsHitTestVisible = false, Visibility = Visibility.Collapsed };
            var face = new Grid();
            face.Children.Add(art);
            face.Children.Add(mark);
            face.Children.Add(ring);
            RoundedClip.Apply(face, 14);
            var button = new Button { Style = Res<Style>("CardButtonStyle"), Width = 224, Height = 336, Margin = new Thickness(0, 0, 24, 28), Content = face };
            button.Click += (s, e) => vm.Toggle(c);
            Action<bool> sync = on =>
            {
                art.Opacity = on ? 0.85 : 1;
                mark.Visibility = on ? Visibility.Visible : Visibility.Collapsed;
                ring.Visibility = on ? Visibility.Visible : Visibility.Collapsed;
                AutomationProperties.SetName(button, c.Title + (on ? ", picked" : ""));
            };
            titleTiles[c.Id] = sync;
            sync(vm.IsPicked(c.Id));
            return button;
        }

        void OnQueryChanged(object sender, TextChangedEventArgs e) => _ = vm.OnQueryAsync(QueryBox.Text);

        void OnShowsChip(object sender, RoutedEventArgs e) { ShowsChip.IsChecked = true; _ = vm.ChooseKindAsync("show"); }

        void OnMoviesChip(object sender, RoutedEventArgs e) { MoviesChip.IsChecked = true; _ = vm.ChooseKindAsync("movie"); }

        // ---- buttons ----

        void OnStart(object sender, RoutedEventArgs e) => vm.Step = TasteStep.Genres;

        async void OnSkip(object sender, RoutedEventArgs e)
        {
            await vm.SkipAsync();
            Close();
        }

        void OnGenreBack(object sender, RoutedEventArgs e)
        {
            if (editing) Close(); else vm.Step = TasteStep.Welcome;
        }

        void OnTitlesBack(object sender, RoutedEventArgs e) => vm.Step = TasteStep.Genres;

        void OnBarAction(object sender, RoutedEventArgs e)
        {
            if (vm.Step == TasteStep.Genres) vm.Step = TasteStep.Titles;
            else _ = vm.FinishAsync();
        }

        void OnOpenDiscover(object sender, RoutedEventArgs e) => ShellPage.Current.GoTop(RouteTable.Search);

        void OnChangePicks(object sender, RoutedEventArgs e) => vm.Step = TasteStep.Titles;

        /// <summary>Leaves: back to where Settings was when editing, otherwise on to Home.</summary>
        void Close()
        {
            if (editing && ShellPage.Current.GoBack()) return;
            ShellPage.Current.GoTop(RouteTable.Home);
        }

        static T Res<T>(string key) where T : class => Application.Current.Resources[key] as T;
    }
}
