using Tachyon.Core;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.ListScreens;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.BookScreens
{
    /// <summary>
    /// A books library as a grid of covers with All, Ebooks, Comics and Audiobooks chips (BooksScreen in Android's MediaScreens.kt).
    /// The parameter is the library id. Reuses the poster grid of My List; a cover opens the book's page.
    /// </summary>
    public sealed partial class BooksPage : Page
    {
        readonly PosterGrid grid = new PosterGrid();
        readonly StackPanel header = new StackPanel { Spacing = 8 };
        readonly StackPanel chipRow = new StackPanel();
        BooksVm vm;

        public BooksPage()
        {
            NavigationCacheMode = NavigationCacheMode.Enabled;
            grid.EmptyText = "No books here yet.";
            grid.Header = header;
            grid.Chosen += item => ShellPage.Current.Go(RouteTable.Book, item.Id);
            header.Children.Add(new TextBlock
            {
                Text = "Books", Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), Margin = new Thickness(0, 0, 0, 12),
            });
            header.Children.Add(Chips.Scroller(chipRow, 96, 96));
            Content = grid;
        }

        protected override async void OnNavigatedTo(NavigationEventArgs e)
        {
            var id = e.Parameter as string;
            if (vm != null && vm.LibraryId == id) return; // coming back: everything is as it was
            vm = new BooksVm(AppSession.Api, id);
            chipRow.Children.Clear();
            foreach (var kind in BookLogic.Kinds) chipRow.Children.Add(Chips.Make(kind.Key, kind.Value, kind.Key == vm.Kind, OnChip));
            grid.Bind(vm.List);
            await vm.List.StartAsync();
        }

        async void OnChip(object sender, RoutedEventArgs e)
        {
            var kind = (string)((FrameworkElement)sender).Tag;
            Chips.Select(chipRow, kind);
            if (kind == vm.Kind) return;
            var list = vm.Choose(kind);
            grid.Bind(list);
            await list.StartAsync();
        }
    }
}
