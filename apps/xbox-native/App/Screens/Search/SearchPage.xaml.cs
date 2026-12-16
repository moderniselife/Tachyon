using System;
using System.Collections.ObjectModel;
using System.Collections.Specialized;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.SearchScreens
{
    /// <summary>
    /// Search (SearchScreen in Android's LibraryScreens.kt, SearchView.swift): a box that works with a keyboard or the
    /// on-screen one, the library's matches as posters, then what it doesn't have to request. Before anything is typed it
    /// shows Discover: tonight's pick and rows built from the profile's taste (DiscoverSection in TasteScreens.kt,
    /// DiscoverView.swift). Films and shows only; Music, Audiobooks, E-books and Live TV matches belong to those areas.
    /// </summary>
    public sealed partial class SearchPage : Page
    {
        readonly SearchVm vm = new SearchVm(AppSession.Api);
        readonly ObservableCollection<CardItem> cards = new ObservableCollection<CardItem>();
        readonly StackPanel genreRow = new StackPanel();
        DiscoverPage shownPage;
        string genreChipsFor;
        bool wasOnPick;

        public SearchPage()
        {
            InitializeComponent();
            NavigationCacheMode = NavigationCacheMode.Enabled;
            Cards.ItemsSource = cards;
            GenreChips.Content = Chips.Scroller(genreRow);
            vm.Results.CollectionChanged += OnResults;
            vm.PropertyChanged += OnVm;
            Problem.Retry += (s, e) => _ = vm.SearchAsync(vm.Query, true);
            DiscoverProblem.Retry += (s, e) => _ = vm.LoadDiscoverAsync();
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            vm.OutsideEnabled = ShellPage.Current?.Features?.RequestsEnabled == true;
            if (vm.Discover == null && !vm.DiscoverLoading) _ = vm.LoadDiscoverAsync();
            Render();
            var idle = Dispatcher.RunIdleAsync(a =>
            {
                if (string.IsNullOrEmpty(Box.Text)) Box.Focus(FocusState.Programmatic);
            });
        }

        // ---- the box ----

        void OnTextChanged(object sender, TextChangedEventArgs e) => _ = vm.SearchAsync(Box.Text);

        void OnSearchClick(object sender, RoutedEventArgs e) => _ = vm.SearchAsync(Box.Text, true);

        void OnBoxKeyDown(object sender, KeyRoutedEventArgs e)
        {
            if (e.Key == VirtualKey.Enter) { e.Handled = true; _ = vm.SearchAsync(Box.Text, true); }
        }

        void OnRequestIt(object sender, RoutedEventArgs e) => ShellPage.Current.Go(RouteTable.Requests, vm.Query.Trim());

        // ---- what's on screen ----

        void OnResults(object sender, NotifyCollectionChangedEventArgs e)
        {
            if (e.Action == NotifyCollectionChangedAction.Add) foreach (TitleCard c in e.NewItems) cards.Add(CardItem.Poster(c));
            else if (e.Action == NotifyCollectionChangedAction.Reset) cards.Clear();
        }

        void OnVm(object sender, PropertyChangedEventArgs e)
        {
            if (e.PropertyName == nameof(SearchVm.Outside)) BuildOutside();
            Render();
        }

        void Render()
        {
            var typed = !string.IsNullOrWhiteSpace(vm.Query);
            DiscoverScroll.Visibility = !typed ? Visibility.Visible : Visibility.Collapsed;
            Cards.Visibility = typed && vm.State == SearchState.Done && !vm.HasNothing ? Visibility.Visible : Visibility.Collapsed;
            Busy.Visibility = typed && vm.State == SearchState.Loading ? Visibility.Visible : Visibility.Collapsed;
            Problem.Visibility = typed && vm.State == SearchState.Failed ? Visibility.Visible : Visibility.Collapsed;
            if (Problem.Visibility == Visibility.Visible) Problem.Message = vm.Error ?? "";
            NoResults.Visibility = typed && vm.HasNothing ? Visibility.Visible : Visibility.Collapsed;
            NoResultsText.Text = "No results for \"" + vm.Query.Trim() + "\".";
            RequestIt.Visibility = vm.OutsideEnabled ? Visibility.Visible : Visibility.Collapsed;
            OutsideSection.Visibility = vm.Outside.Count > 0 ? Visibility.Visible : Visibility.Collapsed;

            if (!typed) RenderDiscover();
        }

        void OnCardClick(object sender, RoutedEventArgs e)
        {
            if (((FrameworkElement)sender).DataContext is CardItem item) Chips.OpenTitle(item.Id);
        }

        void OpenTmdb(string mediaType, long tmdbId) => ShellPage.Current.Go(SearchRoutes.Tmdb, SearchRoutes.TmdbArg(mediaType, tmdbId));

        void BuildOutside()
        {
            OutsideRow.Children.Clear();
            foreach (var h in vm.Outside)
            {
                var hit = h;
                var card = new OutsideCard(h.Title, h.Year, CardItem.Media(h.Poster, 400), h.Asked);
                card.Click += (s, e) => OpenTmdb(hit.MediaType, hit.TmdbId);
                OutsideRow.Children.Add(card);
            }
        }

        // ---- Discover ----

        void RenderDiscover()
        {
            DiscoverBusy.Visibility = vm.DiscoverLoading && vm.Discover == null ? Visibility.Visible : Visibility.Collapsed;
            if (vm.DiscoverError != null && vm.Discover == null)
            {
                DiscoverProblem.Message = vm.DiscoverError;
                DiscoverProblem.Visibility = Visibility.Visible;
            }
            else DiscoverProblem.Visibility = Visibility.Collapsed;
            if (ReferenceEquals(shownPage, vm.Discover)) return;
            shownPage = vm.Discover;
            BuildDiscover(shownPage);
        }

        void BuildDiscover(DiscoverPage page)
        {
            BuildGenreChips(page);
            DiscoverBody.Children.Clear();
            if (page == null) return;
            if (page.Pick != null) DiscoverBody.Children.Add(PickCard(page.Pick));
            if (!page.Personalised)
            {
                var note = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 24, Margin = new Thickness(96, 0, 96, 0) };
                note.Children.Add(new TextBlock { Text = "A shuffle of your library for now.", Style = Res<Style>("MetaStyle"), VerticalAlignment = VerticalAlignment.Center });
                var tell = new Button { Style = Res<Style>("TButtonStyle"), Content = "Tell us your taste" };
                tell.Click += (s, e) => ShellPage.Current.Go(SearchRoutes.Taste, SearchRoutes.TasteEdit);
                note.Children.Add(tell);
                DiscoverBody.Children.Add(note);
            }
            foreach (var section in page.Sections())
            {
                if (section.Request != null) DiscoverBody.Children.Add(RequestRowView(section.Request));
                else if (section.Library != null && section.Library.Items.Count > 0) DiscoverBody.Children.Add(LibraryRowView(section.Library));
            }
            if (wasOnPick)
            {
                wasOnPick = false;
                var idle = Dispatcher.RunIdleAsync(a => FocusPick());
            }
        }

        void BuildGenreChips(DiscoverPage page)
        {
            var signature = page == null ? "" : string.Join(",", page.Genres.Select(g => g.Id));
            if (signature != genreChipsFor)
            {
                genreChipsFor = signature;
                genreRow.Children.Clear();
                if (page != null)
                {
                    genreRow.Children.Add(Chips.Make("", "For you", vm.Genre == null, OnGenreChip));
                    foreach (var g in page.Genres) genreRow.Children.Add(Chips.Make(g.Id, g.Name, vm.Genre == g.Id, OnGenreChip));
                    var surprise = Chips.Make("surprise", "Surprise me", false, OnSurprise);
                    genreRow.Children.Add(surprise);
                }
            }
            Chips.Select(genreRow, vm.Genre ?? "");
            GenreChips.Visibility = page == null ? Visibility.Collapsed : Visibility.Visible;
        }

        void OnGenreChip(object sender, RoutedEventArgs e)
        {
            var key = (string)((FrameworkElement)sender).Tag;
            _ = vm.ChooseGenreAsync(string.IsNullOrEmpty(key) ? null : key);
        }

        void OnSurprise(object sender, RoutedEventArgs e)
        {
            ((Windows.UI.Xaml.Controls.Primitives.ToggleButton)sender).IsChecked = false;
            _ = vm.SurpriseAsync();
        }

        UIElement LibraryRowView(DiscoverRow row)
        {
            var section = new SectionRow { Title = row.Title };
            var stack = new StackPanel { Style = Res<Style>("RowStackStyle") };
            foreach (var c in row.Items)
            {
                var card = c;
                // the reason it is suggested takes the place of the card's own detail line
                var item = row.Landscape ? CardItem.Landscape(card) : CardItem.Poster(card);
                var meta = string.IsNullOrWhiteSpace(card.Reason) ? item.Meta : card.Reason;
                if (row.Landscape)
                {
                    var lc = new LandscapeCard { Title = item.Title, Meta = meta, ImageUrl = item.ImageUrl, Bg = item.Bg, Progress = item.Progress, Badge = item.Badge };
                    lc.Click += (s, e) => OpenDiscover(card);
                    stack.Children.Add(lc);
                }
                else
                {
                    var pc = new PosterCard { Title = item.Title, Meta = meta, ImageUrl = item.ImageUrl, Bg = item.Bg, Progress = item.Progress, Badge = item.Badge };
                    pc.Click += (s, e) => OpenDiscover(card);
                    stack.Children.Add(pc);
                }
            }
            section.Content = new ScrollViewer { Style = Res<Style>("RowScrollerStyle"), Content = stack };
            return section;
        }

        UIElement RequestRowView(RequestRow row)
        {
            var section = new SectionRow { Title = row.Title };
            var stack = new StackPanel { Style = Res<Style>("RowStackStyle") };
            // films and shows the server doesn't have: each opens its details-and-request page
            foreach (var s in row.Items)
            {
                var suggestion = s;
                var card = new OutsideCard(s.Title, s.Year, CardItem.Media(s.Poster, 400), s.Requested);
                card.Click += (x, y) => OpenTmdb(suggestion.MediaType, suggestion.TmdbId);
                stack.Children.Add(card);
            }
            section.Content = new ScrollViewer { Style = Res<Style>("RowScrollerStyle"), Content = stack };
            return section;
        }

        void OpenDiscover(TitleCard card)
        {
            _ = vm.RecordOpenAsync(card.Id);
            Chips.OpenTitle(card.Id);
        }

        StackPanel pickButtons;

        UIElement PickCard(DiscoverPick p)
        {
            var host = new Grid { Height = 420, Margin = new Thickness(96, 0, 96, 0) };
            var art = new ArtBox { ImageUrl = CardItem.Media(p.Art?.Backdrop ?? p.Art?.Thumb, 1280), Bg = p.Art?.Bg, Title = "", Shade = true, DecodeWidth = 1280 };
            host.Children.Add(art);
            RoundedClip.Apply(host, 24);
            // the picture fades to night on the left, where the words are
            host.Children.Add(new Border
            {
                Background = new LinearGradientBrush
                {
                    StartPoint = new Windows.Foundation.Point(0, 0),
                    EndPoint = new Windows.Foundation.Point(1, 0),
                    GradientStops =
                    {
                        new GradientStop { Color = Windows.UI.Color.FromArgb(0xE6, 0x07, 0x08, 0x0D), Offset = 0 },
                        new GradientStop { Color = Windows.UI.Color.FromArgb(0x4D, 0x07, 0x08, 0x0D), Offset = 0.6 },
                        new GradientStop { Color = Windows.UI.Color.FromArgb(0x00, 0x07, 0x08, 0x0D), Offset = 1 },
                    },
                },
                IsHitTestVisible = false,
            });
            var text = new StackPanel { VerticalAlignment = VerticalAlignment.Bottom, HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(48), Spacing = 10, MaxWidth = 900 };
            text.Children.Add(new TextBlock { Text = "Tonight's pick", Style = Res<Style>("MetaStyle"), FontWeight = Windows.UI.Text.FontWeights.SemiBold });
            text.Children.Add(new TextBlock { Text = p.Title, Style = Res<Style>("PageTitleStyle"), Foreground = Res<Brush>("InkBrush"), MaxLines = 2, TextTrimming = TextTrimming.CharacterEllipsis, TextWrapping = TextWrapping.Wrap });
            var why = string.Join(" · ", new[] { p.Reason, p.Meta }.Where(x => !string.IsNullOrWhiteSpace(x)));
            if (why.Length > 0) text.Children.Add(new TextBlock { Text = why, Style = Res<Style>("MetaStyle"), TextTrimming = TextTrimming.CharacterEllipsis, TextWrapping = TextWrapping.NoWrap });
            if (!string.IsNullOrWhiteSpace(p.Overview))
                text.Children.Add(new TextBlock { Text = p.Overview, Style = Res<Style>("MetaStyle"), MaxLines = 2, TextWrapping = TextWrapping.Wrap, TextTrimming = TextTrimming.CharacterEllipsis });

            pickButtons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, Margin = new Thickness(0, 8, 0, 0) };
            if (p.Playable)
            {
                var play = new Button { Style = Res<Style>("PrimaryButtonStyle") };
                var inner = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
                inner.Children.Add(new TIcon { Glyph = "Play", Size = 28, VerticalAlignment = VerticalAlignment.Center });
                inner.Children.Add(new TextBlock { Text = "Play", VerticalAlignment = VerticalAlignment.Center });
                play.Content = inner;
                play.Click += (s, e) => ShellPage.Current.Go(RouteTable.Player, p.Id);
                pickButtons.Children.Add(play);
            }
            pickButtons.Children.Add(PickButton("Something else", () => { wasOnPick = true; _ = vm.NextPickAsync(); }));
            pickButtons.Children.Add(PickButton("More", () => { _ = vm.RecordOpenAsync(p.Id); Chips.OpenTitle(p.Id); }));
            pickButtons.Children.Add(PickButton("Not interested", () => { wasOnPick = true; _ = vm.NotInterestedAsync(p.Id); }));
            text.Children.Add(pickButtons);
            host.Children.Add(text);
            return host;
        }

        static Button PickButton(string label, Action click)
        {
            var b = new Button { Style = Res<Style>("TButtonStyle"), Content = label };
            b.Click += (s, e) => click();
            return b;
        }

        void FocusPick() => (pickButtons?.Children.FirstOrDefault() as Control)?.Focus(FocusState.Programmatic);

        static T Res<T>(string key) where T : class => Application.Current.Resources[key] as T;
    }
}
