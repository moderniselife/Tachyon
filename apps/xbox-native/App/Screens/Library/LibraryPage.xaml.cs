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
    /// One library as a grid of posters with one line of tools (Show, Sort, Categories), loading more as the end comes into view
    /// (LibraryScreen in Android's LibraryScreens.kt, LibraryView.swift). The parameter is the library id.
    /// The page is kept when a title is opened from it, so Back returns to the same place in the grid.
    /// </summary>
    public sealed partial class LibraryPage : Page
    {
        readonly ObservableCollection<CardItem> cards = new ObservableCollection<CardItem>();
        LibraryVm vm;
        readonly StackPanel tools = new StackPanel();
        string toolsFor;
        int hiddenSeen;
        bool focusedOnce;

        public LibraryPage()
        {
            InitializeComponent();
            NavigationCacheMode = NavigationCacheMode.Enabled;
            Cards.ItemsSource = cards;
            Tools.Content = Chips.Scroller(tools, 96, 96);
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
            toolsFor = null;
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
            CountText.Text = vm.Switcher.FirstOrDefault(l => l.Id == vm.LibraryId)?.CountLabel ?? "";
            BuildTools();
            Busy.Visibility = vm.Loading ? Visibility.Visible : Visibility.Collapsed;
            if (vm.Error != null)
            {
                Problem.Message = vm.Error;
                Problem.Visibility = Visibility.Visible;
            }
            else Problem.Visibility = Visibility.Collapsed;
            Empty.Visibility = vm.IsEmpty ? Visibility.Visible : Visibility.Collapsed;
        }

        /// <summary>Show, Sort and Categories, each opening a short list, then the picked categories as chips that take themselves off.</summary>
        void BuildTools()
        {
            var signature = vm.Filter + "|" + vm.Sort + "|" + string.Join(",", vm.Categories.Select(id => id + "=" + vm.NameOf(id)));
            if (signature == toolsFor) return;
            toolsFor = signature;
            var on = tools.Children.OfType<Control>().FirstOrDefault(c => c.FocusState != FocusState.Unfocused)?.Tag as string;
            tools.Children.Clear();
            tools.Children.Add(Tool("show", "Show: " + vm.Filters.FirstOrDefault(f => f.Key == vm.Filter).Value, PickFilter));
            tools.Children.Add(Tool("sort", "Sort: " + vm.Sorts.FirstOrDefault(s => s.Key == vm.Sort).Value, PickSort));
            tools.Children.Add(Tool("categories", "Categories", OpenCategories));
            foreach (var id in vm.Categories) tools.Children.Add(Chips.Make(id, vm.NameOf(id) + "  ✕", true, OnCategoryChip));
            if (vm.Categories.Count > 1) tools.Children.Add(Tool("clear", "Clear", () => _ = vm.ClearCategories(), false));
            if (on == null) return;
            // keep the cursor where it was (a category that was just taken off leaves it on Categories)
            var row = tools.Children.OfType<Control>().ToList();
            var again = row.FirstOrDefault(c => (string)c.Tag == on) ?? row[2];
            tools.UpdateLayout();
            again.Focus(FocusState.Programmatic);
        }

        static Button Tool(string key, string label, Action open, bool arrow = true)
        {
            var content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            content.Children.Add(new TextBlock { Text = label, VerticalAlignment = VerticalAlignment.Center });
            if (arrow) content.Children.Add(new TIcon { Glyph = "Down", Size = 24, VerticalAlignment = VerticalAlignment.Center });
            var b = new Button { Style = (Style)Application.Current.Resources["TButtonStyle"], Content = content, Tag = key, Padding = new Thickness(32, 0, 32, 0) };
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(b, label);
            b.Click += (s, e) => open();
            return b;
        }

        async void PickFilter()
        {
            var key = await Titles.TitleDialogs.PickAsync("Show", vm.Filters, vm.Filter);
            if (key != null) await vm.ApplyFilter(key);
        }

        async void PickSort()
        {
            var key = await Titles.TitleDialogs.PickAsync("Sort", vm.Sorts, vm.Sort);
            if (key != null) await vm.ApplySort(key);
        }

        async void OpenCategories()
        {
            await Home.CategorySheet.ShowAsync(_ => { }, vm.Kind == "movies" ? "movies" : "shows", id => vm.Categories.Contains(id), id => _ = vm.ToggleCategory(id));
            await vm.ResolveNamesAsync();
        }

        void OnCategoryChip(object sender, RoutedEventArgs e) => _ = vm.ToggleCategory((string)((FrameworkElement)sender).Tag);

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
