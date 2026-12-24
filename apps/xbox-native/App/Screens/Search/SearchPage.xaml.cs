using System;
using System.Collections.ObjectModel;
using System.Collections.Specialized;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.MusicScreens;
using Tachyon.XboxNative.Player;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Automation;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.SearchScreens
{
    /// <summary>
    /// Search (SearchScreen in Android's LibraryScreens.kt, SearchView.swift): a box that works with a keyboard or the
    /// on-screen one, the library's matches and what it doesn't have (to request) mixed in one grid of posters, best match first. Before anything is typed it
    /// shows Discover: tonight's pick and rows built from the profile's taste (DiscoverSection in TasteScreens.kt,
    /// DiscoverView.swift). The chips pick Films &amp; shows, Music, Audiobooks or E-books; each shows what the library has and
    /// what can be requested together, and every poster has a chip that plays it or asks for it without opening its page.
    /// Live TV matches belong to Live TV.
    /// </summary>
    public sealed partial class SearchPage : Page
    {
        readonly SearchVm vm = new SearchVm(AppSession.Api);
        readonly ObservableCollection<CardItem> cards = new ObservableCollection<CardItem>();
        readonly ObservableCollection<CardItem> hiddenCards = new ObservableCollection<CardItem>();
        string hiddenFor;
        bool hiddenOpen;
        readonly StackPanel genreRow = new StackPanel();
        readonly StackPanel kindRow = new StackPanel();
        readonly StackPanel categoryRow = new StackPanel();
        string pillsFor;
        int hiddenSeen;
        string kindChipsFor;
        DiscoverPage shownPage;
        string genreChipsFor;
        bool wasOnPick;

        public SearchPage()
        {
            InitializeComponent();
            NavigationCacheMode = NavigationCacheMode.Enabled;
            Cards.ItemsSource = cards;
            HiddenCards.ItemsSource = hiddenCards;
            GenreChips.Content = Chips.Scroller(genreRow);
            KindChips.Content = Chips.Scroller(kindRow);
            CategoryChips.Content = Chips.Scroller(categoryRow);
            vm.PropertyChanged += OnVm;
            vm.NamesChanged += Render;
            Problem.Retry += (s, e) => _ = vm.SearchAsync(vm.Query, true);
            DiscoverProblem.Retry += (s, e) => _ = vm.LoadDiscoverAsync();
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            vm.OutsideEnabled = ShellPage.Current?.Features?.RequestsEnabled == true;
            vm.MusicEnabled = ShellPage.Current?.Features?.Music.Any() == true;
            vm.BooksEnabled = ShellPage.Current?.Features?.Books.Any() == true;
            _ = vm.LoadRequestStatusAsync();
            _ = vm.LoadPillsAsync();
            if (hiddenSeen != CategoryPills.HiddenVersion)
            {
                // a category was hidden or brought back in Settings: what's shown is out of date
                hiddenSeen = CategoryPills.HiddenVersion;
                if (!string.IsNullOrWhiteSpace(vm.Query)) _ = vm.SearchAsync(vm.Query, true);
            }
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

        void BuildCards()
        {
            cards.Clear();
            foreach (var e in vm.Mixed) cards.Add(CardItem.Search(e, vm.PillOf(e)));
        }

        void OnToggleHidden(object sender, RoutedEventArgs e)
        {
            hiddenOpen = !hiddenOpen;
            RenderHidden();
        }

        /// <summary>"Hidden by you (N)", folded by default at the very bottom of the grid; a new search folds it again.</summary>
        void BuildHidden()
        {
            var signature = vm.Query.Trim() + "|" + string.Join(",", vm.Hidden.Select(c => c.Id));
            if (signature == hiddenFor) return;
            hiddenFor = signature;
            hiddenOpen = false;
            hiddenCards.Clear();
            foreach (var e in SearchMix.Titles(vm.Hidden, null, vm.Query.Trim())) hiddenCards.Add(CardItem.Search(e, vm.PillOf(e)));
        }

        void RenderHidden()
        {
            var video = vm.ShownKind == SearchVm.Video;
            HiddenPanel.Visibility = video && hiddenCards.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
            NoneText.Visibility = vm.Mixed.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
            NoneText.Text = "No results for \"" + vm.Query.Trim() + "\".";
            HiddenToggle.Content = "Hidden by you (" + hiddenCards.Count + ")  " + (hiddenOpen ? "▴" : "▾");
            AutomationProperties.SetName(HiddenToggle, "Hidden by you, " + hiddenCards.Count + (hiddenOpen ? ", expanded" : ", collapsed"));
            HiddenBody.Visibility = hiddenOpen ? Visibility.Visible : Visibility.Collapsed;
        }

        void OnVm(object sender, PropertyChangedEventArgs e)
        {
            if (e.PropertyName == nameof(SearchVm.Mixed) || e.PropertyName == nameof(SearchVm.CanRequest)) BuildCards();
            Render();
        }

        string Placeholder()
        {
            switch (vm.ShownKind)
            {
                case SearchVm.Music: return "Search artists and albums";
                case SearchVm.Audiobook: return "Search audiobooks and authors";
                case SearchVm.Ebook: return "Search e-books and authors";
                default: return "Search titles";
            }
        }

        void BuildKindChips()
        {
            var kinds = vm.Kinds;
            var signature = string.Join(",", kinds.Select(k => k.Key));
            if (signature != kindChipsFor)
            {
                kindChipsFor = signature;
                kindRow.Children.Clear();
                foreach (var k in kinds) kindRow.Children.Add(Chips.Make(k.Key, k.Value, vm.ShownKind == k.Key, OnKindChip));
            }
            Chips.Select(kindRow, vm.ShownKind);
            KindChips.Visibility = kinds.Count > 1 ? Visibility.Visible : Visibility.Collapsed;
            // Categories follows on the same line, or starts it when there is only one kind
            kindRow.Padding = new Thickness(96, 12, 12, 12);
            categoryRow.Padding = new Thickness(kinds.Count > 1 ? 12 : 96, 12, 96, 12);
        }

        // Categories: a button that opens the same sheet as Home's, and what is picked as chips that take it off.
        void BuildCategoryChips()
        {
            var signature = string.Join(",", vm.Categories.Select(id => id + "=" + vm.NameOf(id)));
            if (signature != pillsFor)
            {
                pillsFor = signature;
                categoryRow.Children.Clear();
                categoryRow.Children.Add(Chips.Make("", vm.Categories.Count == 0 ? "Categories ▾" : "Categories (" + vm.Categories.Count + ") ▾", false, OnOpenCategories));
                foreach (var id in vm.Categories) categoryRow.Children.Add(Chips.Make(id, vm.NameOf(id) + "  ✕", true, OnCategoryChip));
                if (vm.Categories.Count > 1) categoryRow.Children.Add(Chips.Make("", "Clear", false, OnClearCategories));
            }
            foreach (var b in categoryRow.Children.OfType<Windows.UI.Xaml.Controls.Primitives.ToggleButton>())
                b.IsChecked = !string.IsNullOrEmpty((string)b.Tag);
            CategoryChips.Visibility = vm.ShownKind == SearchVm.Video ? Visibility.Visible : Visibility.Collapsed;
        }

        async void OnOpenCategories(object sender, RoutedEventArgs e)
        {
            ((Windows.UI.Xaml.Controls.Primitives.ToggleButton)sender).IsChecked = false;
            await Home.CategorySheet.ShowAsync(_ => { }, "all", id => vm.Categories.Contains(id), id => _ = vm.ToggleCategoryAsync(id));
            await vm.ResolveNamesAsync();
        }

        void OnCategoryChip(object sender, RoutedEventArgs e) => _ = vm.ToggleCategoryAsync((string)((FrameworkElement)sender).Tag);

        void OnClearCategories(object sender, RoutedEventArgs e) => _ = vm.ClearCategoriesAsync();

        void OnKindChip(object sender, RoutedEventArgs e) => _ = vm.ChooseKindAsync((string)((FrameworkElement)sender).Tag);

        void Render()
        {
            var typed = !string.IsNullOrWhiteSpace(vm.Query);
            var video = vm.ShownKind == SearchVm.Video;
            BuildKindChips();
            BuildCategoryChips();
            Box.PlaceholderText = Placeholder();
            AutomationProperties.SetName(Box, Placeholder());
            // before anything is typed: Discover for films and shows, a line of help for the other kinds
            DiscoverScroll.Visibility = !typed && video ? Visibility.Visible : Visibility.Collapsed;
            Hint.Visibility = !typed && !video ? Visibility.Visible : Visibility.Collapsed;
            Hint.Text = "Type to search " + (vm.ShownKind == SearchVm.Music ? "music" : vm.ShownKind == SearchVm.Audiobook ? "audiobooks" : "e-books") + ".";
            Notice.Text = vm.RequestError ?? "";
            Notice.Visibility = string.IsNullOrEmpty(vm.RequestError) ? Visibility.Collapsed : Visibility.Visible;
            BuildHidden();
            RenderHidden();
            Cards.Visibility = typed && vm.State == SearchState.Done && !vm.HasNothing ? Visibility.Visible : Visibility.Collapsed;
            Busy.Visibility = typed && vm.State == SearchState.Loading ? Visibility.Visible : Visibility.Collapsed;
            Problem.Visibility = typed && vm.State == SearchState.Failed ? Visibility.Visible : Visibility.Collapsed;
            if (Problem.Visibility == Visibility.Visible) Problem.Message = vm.Error ?? "";
            NoResults.Visibility = typed && vm.HasNothing ? Visibility.Visible : Visibility.Collapsed;
            NoResultsText.Text = "No " + (video ? "results" : vm.ShownKind == SearchVm.Music ? "music" : vm.ShownKind == SearchVm.Audiobook ? "audiobooks" : "e-books") + " for \"" + vm.Query.Trim() + "\".";
            RequestIt.Visibility = video && vm.OutsideEnabled ? Visibility.Visible : Visibility.Collapsed;

            if (!typed && video) RenderDiscover();
        }

        /// <summary>The poster opens its page: the title, the artist or album, the book, or the request page of what the library doesn't have.</summary>
        void OnCardClick(object sender, RoutedEventArgs e)
        {
            if (!(((FrameworkElement)sender).DataContext is CardItem item) || item.Entry == null) return;
            var entry = item.Entry;
            var shell = ShellPage.Current;
            switch (entry.Kind)
            {
                case SearchEntryKind.Title:
                    if (entry.Outside != null) OpenTmdb(entry.Outside.MediaType, entry.Outside.TmdbId);
                    else Chips.OpenTitle(entry.Library.Id);
                    break;
                case SearchEntryKind.Artist:
                    if (entry.LibraryArtist != null) shell.Go(RouteTable.ArtistDetail, entry.LibraryArtist.Id);
                    else shell.Go(RequestRoutes.MusicArtist, entry.AskArtist.Mbid);
                    break;
                case SearchEntryKind.Album:
                    if (entry.LibraryAlbum != null) shell.Go(RouteTable.AlbumDetail, entry.LibraryAlbum.Id);
                    else shell.Go(RequestRoutes.MusicAlbum, entry.AskAlbum.Mbid);
                    break;
                default:
                    // a book the library has opens its page; one to request has no page, so pressing it asks for it
                    if (entry.LibraryBook != null) shell.Go(RouteTable.Book, entry.LibraryBook.Id);
                    else OnChipClick(sender, e);
                    break;
            }
        }

        /// <summary>The chip plays it, asks for it, or (a show's seasons, an artist's albums) opens the page to choose on.</summary>
        void OnChipClick(object sender, RoutedEventArgs e)
        {
            var card = sender as PosterCard;
            if (!(((FrameworkElement)sender).DataContext is CardItem item) || item.Entry == null) return;
            switch (SearchChips.ActionFor(item.Entry, vm.CanRequest))
            {
                case ChipAction.Play: _ = PlayAsync(item.Entry); break;
                case ChipAction.RequestNow: _ = RequestAsync(card, item); break;
                case ChipAction.OpenPage: OnCardClick(sender, e); break;
            }
        }

        async System.Threading.Tasks.Task RequestAsync(PosterCard card, CardItem item)
        {
            if (card != null) card.Busy = true;
            var done = await vm.RequestAsync(item.Entry);
            if (card != null)
            {
                card.Busy = false;
                if (done)
                {
                    // it stays "Requested": a label now, so the focus goes back to the poster
                    item.Pill = "requested";
                    card.Pill = "requested";
                    card.Focus();
                }
            }
        }

        async System.Threading.Tasks.Task PlayAsync(SearchEntry e)
        {
            var shell = ShellPage.Current;
            string problem = null;
            switch (e.Kind)
            {
                case SearchEntryKind.Title:
                    // a film plays itself, a show its next episode; if that can't be found out, its page opens
                    var id = await vm.PlayTargetAsync(e.Library);
                    if (id == null) Chips.OpenTitle(e.Library.Id);
                    else shell.Go(RouteTable.Player, id);
                    break;
                case SearchEntryKind.Artist: problem = await MusicPlayer.Instance.PlayArtistAsync(e.LibraryArtist.Id, false); break;
                case SearchEntryKind.Album: problem = await MusicPlayer.Instance.PlayAlbumAsync(e.LibraryAlbum.Id, false); break;
                default:
                    // an audiobook starts where it left off; an e-book opens in the reader
                    if (e.LibraryBook.Kind == "audiobook") shell.Go(RouteTable.Player, PlayerArgs.ForBook(e.LibraryBook.Id));
                    else shell.Go(RouteTable.BookReader, e.LibraryBook.Id);
                    break;
            }
            if (problem != null) { Notice.Text = problem; Notice.Visibility = Visibility.Visible; }
        }

        void OpenTmdb(string mediaType, long tmdbId) => ShellPage.Current.Go(SearchRoutes.Tmdb, SearchRoutes.TmdbArg(mediaType, tmdbId));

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
            var art = new ArtBox { ImageUrl = CardItem.Media(p.Art?.Backdrop ?? p.Art?.Thumb, 1920), Bg = p.Art?.Bg, Title = "", Shade = true, DecodeWidth = 1920 };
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
            var text = new StackPanel { VerticalAlignment = VerticalAlignment.Bottom, HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(48), Spacing = 10 };
            text.Children.Add(new TextBlock { Text = "Tonight's pick", Style = Res<Style>("MetaStyle"), FontWeight = Windows.UI.Text.FontWeights.SemiBold });
            text.Children.Add(new TextBlock { Text = p.Title, Style = Res<Style>("PageTitleStyle"), Foreground = Res<Brush>("InkBrush"), MaxWidth = 900, HorizontalAlignment = HorizontalAlignment.Left, MaxLines = 2, TextTrimming = TextTrimming.CharacterEllipsis, TextWrapping = TextWrapping.Wrap });
            var why = string.Join(" · ", new[] { p.Reason, p.Meta }.Where(x => !string.IsNullOrWhiteSpace(x)));
            if (why.Length > 0) text.Children.Add(new TextBlock { Text = why, Style = Res<Style>("MetaStyle"), TextTrimming = TextTrimming.CharacterEllipsis, TextWrapping = TextWrapping.NoWrap });
            if (!string.IsNullOrWhiteSpace(p.Overview))
                text.Children.Add(new TextBlock { Text = p.Overview, Style = Res<Style>("MetaStyle"), MaxWidth = 900, HorizontalAlignment = HorizontalAlignment.Left, MaxLines = 2, TextWrapping = TextWrapping.Wrap, TextTrimming = TextTrimming.CharacterEllipsis });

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
