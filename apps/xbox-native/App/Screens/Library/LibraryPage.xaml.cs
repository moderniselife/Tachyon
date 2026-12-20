using System;
using System.Collections.ObjectModel;
using System.Collections.Specialized;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.LibraryScreens
{
    /// <summary>
    /// One library as a grid of posters with filter and sort chips, loading more as the end comes into view
    /// (LibraryScreen in Android's LibraryScreens.kt, LibraryView.swift). The parameter is the library id.
    /// The page is kept when a title is opened from it, so Back returns to the same place in the grid.
    /// </summary>
    public sealed partial class LibraryPage : Page
    {
        readonly ObservableCollection<CardItem> cards = new ObservableCollection<CardItem>();
        LibraryVm vm;
        readonly StackPanel libraryRow = new StackPanel();
        readonly StackPanel filterRow = new StackPanel();
        readonly StackPanel sortRow = new StackPanel();
        readonly StackPanel categoryRow = new StackPanel();
        string pillsFor;
        int hiddenSeen;
        string builtFor;
        bool focusedOnce;

        public LibraryPage()
        {
            InitializeComponent();
            NavigationCacheMode = NavigationCacheMode.Enabled;
            Cards.ItemsSource = cards;
            LibraryChips.Content = Chips.Scroller(libraryRow);
            FilterChips.Content = Chips.Scroller(filterRow);
            SortChips.Content = Chips.Scroller(sortRow);
            CategoryChips.Content = Chips.Scroller(categoryRow);
            Problem.Retry += (s, e) => _ = vm?.LoadMoreAsync();
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            var id = e.Parameter as string;
            // coming back: everything is as it was, unless the hide list changed meanwhile
            if (vm != null && vm.LibraryId == id && hiddenSeen == CategoryPills.HiddenVersion) return;
            hiddenSeen = CategoryPills.HiddenVersion;
            Detach();
            cards.Clear();
            focusedOnce = false;
            builtFor = null;
            pillsFor = null;
            vm = new LibraryVm(AppSession.Api, id);
            vm.Items.CollectionChanged += OnItems;
            vm.PropertyChanged += OnVm;
            vm.NamesChanged += Render;
            Render();
            _ = StartAsync(vm);
        }

        static async System.Threading.Tasks.Task StartAsync(LibraryVm v)
        {
            await v.StartAsync();
            await v.LoadPillsAsync();
        }

        void Detach()
        {
            if (vm == null) return;
            vm.Items.CollectionChanged -= OnItems;
            vm.PropertyChanged -= OnVm;
            vm.NamesChanged -= Render;
        }

        void OnItems(object sender, NotifyCollectionChangedEventArgs e)
        {
            if (e.Action == NotifyCollectionChangedAction.Add)
            {
                foreach (TitleCard c in e.NewItems) cards.Add(CardItem.Poster(c));
                if (!focusedOnce && cards.Count > 0)
                {
                    focusedOnce = true;
                    var idle = Dispatcher.RunIdleAsync(a => FocusFirstCard());
                }
            }
            else if (e.Action == NotifyCollectionChangedAction.Reset) cards.Clear();
            Render();
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        void Render()
        {
            if (vm == null) return;
            TitleText.Text = string.IsNullOrWhiteSpace(vm.Name) ? "Library" : vm.Name;
            BuildChips();
            Busy.Visibility = vm.Loading ? Visibility.Visible : Visibility.Collapsed;
            if (vm.Error != null)
            {
                Problem.Message = vm.Error;
                Problem.Visibility = Visibility.Visible;
            }
            else Problem.Visibility = Visibility.Collapsed;
            Empty.Visibility = vm.IsEmpty ? Visibility.Visible : Visibility.Collapsed;
        }

        void BuildChips()
        {
            // rebuilt only when what they list changes, so focus stays on the chip that was just chosen
            var signature = vm.Kind + "|" + string.Join(",", vm.Switcher.Select(l => l.Id));
            if (signature != builtFor)
            {
                builtFor = signature;
                libraryRow.Children.Clear();
                if (vm.Switcher.Count > 1)
                    foreach (var l in vm.Switcher)
                        libraryRow.Children.Add(Chips.Make(l.Id, l.Name + (string.IsNullOrWhiteSpace(l.CountLabel) ? "" : "  " + l.CountLabel), l.Id == vm.LibraryId, OnLibraryChip));
                LibraryChips.Visibility = vm.Switcher.Count > 1 ? Visibility.Visible : Visibility.Collapsed;
                filterRow.Children.Clear();
                foreach (var f in vm.Filters) filterRow.Children.Add(Chips.Make(f.Key, f.Value, f.Key == vm.Filter, OnFilterChip));
                sortRow.Children.Clear();
                sortRow.Children.Add(new TextBlock { Text = "Sort", VerticalAlignment = VerticalAlignment.Center, FontSize = 24, Foreground = (Windows.UI.Xaml.Media.Brush)Application.Current.Resources["Ink2Brush"] });
                foreach (var s in vm.Sorts) sortRow.Children.Add(Chips.Make(s.Key, s.Value, s.Key == vm.Sort, OnSortChip));
            }
            BuildCategoryChips();
            Chips.Select(filterRow, vm.Filter);
            foreach (var b in sortRow.Children.OfType<Windows.UI.Xaml.Controls.Primitives.ToggleButton>()) b.IsChecked = (string)b.Tag == vm.Sort;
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
            CategoryChips.Visibility = true ? Visibility.Visible : Visibility.Collapsed;
        }

        async void OnOpenCategories(object sender, RoutedEventArgs e)
        {
            ((Windows.UI.Xaml.Controls.Primitives.ToggleButton)sender).IsChecked = false;
            await Home.CategorySheet.ShowAsync(_ => { }, vm.Kind == "movies" ? "movies" : "shows", id => vm.Categories.Contains(id), id => _ = vm.ToggleCategory(id));
            await vm.ResolveNamesAsync();
        }

        void OnCategoryChip(object sender, RoutedEventArgs e) => _ = vm.ToggleCategory((string)((FrameworkElement)sender).Tag);

        void OnClearCategories(object sender, RoutedEventArgs e) => _ = vm.ClearCategories();

        void OnLibraryChip(object sender, RoutedEventArgs e)
        {
            var id = (string)((FrameworkElement)sender).Tag;
            if (id == vm.LibraryId) { Chips.Select(libraryRow, id); return; }
            ShellPage.Current.GoTop(RouteTable.Library, id);
        }

        void OnFilterChip(object sender, RoutedEventArgs e) => _ = vm.ApplyFilter((string)((FrameworkElement)sender).Tag);

        void OnSortChip(object sender, RoutedEventArgs e) => _ = vm.ApplySort((string)((FrameworkElement)sender).Tag);

        void OnCardClick(object sender, RoutedEventArgs e)
        {
            if (((FrameworkElement)sender).DataContext is CardItem item) Chips.OpenTitle(item.Id);
        }

        void OnContainerContentChanging(ListViewBase sender, ContainerContentChangingEventArgs args)
        {
            if (vm != null && vm.NeedsMore(args.ItemIndex)) _ = vm.LoadMoreAsync();
        }

        void FocusFirstCard()
        {
            if (Cards.ContainerFromIndex(0) is GridViewItem item && item.ContentTemplateRoot is PosterCard card) card.Focus();
        }
    }
}
