using System.Collections.ObjectModel;
using System.Collections.Specialized;
using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Home;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.MusicScreens
{
    /// <summary>
    /// A music library (MusicScreen in Android's MusicScreens.kt): For you (rows of albums picked for this profile), Albums and
    /// Artists as grids that load more as the end comes into view. The parameter is the library id. The page is kept when an album
    /// or artist is opened from it, so Back returns to the same place.
    /// </summary>
    public sealed partial class MusicPage : Page
    {
        const string ForYou = "picks", AlbumsTab = "albums", ArtistsTab = "artists", PlaylistsTab = "playlists";

        readonly ObservableCollection<MusicTileItem> albums = new ObservableCollection<MusicTileItem>();
        readonly ObservableCollection<MusicTileItem> artists = new ObservableCollection<MusicTileItem>();
        readonly StackPanel chipRow = new StackPanel();
        readonly MusicPlaylistsView playlists = new MusicPlaylistsView();
        MusicLibraryVm vm;
        string tab = ForYou;
        bool focusedOnce;

        public MusicPage()
        {
            InitializeComponent();
            NavigationCacheMode = NavigationCacheMode.Enabled;
            AlbumsGrid.ItemsSource = albums;
            ArtistsGrid.ItemsSource = artists;
            chipRow.Children.Add(Chips.Make(ForYou, "For you", true, OnTab));
            chipRow.Children.Add(Chips.Make(AlbumsTab, "Albums", false, OnTab));
            chipRow.Children.Add(Chips.Make(ArtistsTab, "Artists", false, OnTab));
            chipRow.Children.Add(Chips.Make(PlaylistsTab, "Playlists", false, OnTab));
            PlaylistsHost.Content = playlists;
            TabChips.Content = Chips.Scroller(chipRow, 12, 12);
            Problem.Retry += (s, e) => Retry();
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e) => playlists.Deactivate();

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            var id = e.Parameter as string;
            if (vm != null && vm.LibraryId == id)
            {
                if (tab == PlaylistsTab) playlists.Activate(); // coming back: a playlist may have changed
                return; // everything else is as it was
            }
            Detach();
            albums.Clear();
            artists.Clear();
            focusedOnce = false;
            tab = ForYou;
            Chips.Select(chipRow, tab);
            vm = new MusicLibraryVm(AppSession.Api, id);
            vm.Albums.Items.CollectionChanged += OnAlbums;
            vm.Artists.Items.CollectionChanged += OnArtists;
            vm.Albums.PropertyChanged += OnVm;
            vm.Artists.PropertyChanged += OnVm;
            vm.PropertyChanged += OnVm;
            ShowTab();
            _ = vm.StartAsync();
        }

        void Detach()
        {
            if (vm == null) return;
            vm.Albums.Items.CollectionChanged -= OnAlbums;
            vm.Artists.Items.CollectionChanged -= OnArtists;
            vm.Albums.PropertyChanged -= OnVm;
            vm.Artists.PropertyChanged -= OnVm;
            vm.PropertyChanged -= OnVm;
        }

        void OnVm(object sender, PropertyChangedEventArgs e)
        {
            if (e.PropertyName == nameof(MusicLibraryVm.Picks)) BuildPicks();
            Render();
        }

        void OnAlbums(object sender, NotifyCollectionChangedEventArgs e) => Mirror<AlbumCard>(e, albums, MusicTileItem.Album, AlbumsTab);

        void OnArtists(object sender, NotifyCollectionChangedEventArgs e) => Mirror<ArtistCard>(e, artists, MusicTileItem.Artist, ArtistsTab);

        void Mirror<T>(NotifyCollectionChangedEventArgs e, ObservableCollection<MusicTileItem> to, System.Func<T, MusicTileItem> make, string forTab)
        {
            if (e.Action == NotifyCollectionChangedAction.Add) foreach (T c in e.NewItems) to.Add(make(c));
            else if (e.Action == NotifyCollectionChangedAction.Reset) to.Clear();
            if (tab == forTab) FocusFirstOnce();
            Render();
        }

        void OnTab(object sender, RoutedEventArgs e)
        {
            tab = (string)((FrameworkElement)sender).Tag;
            Chips.Select(chipRow, tab);
            focusedOnce = false;
            ShowTab();
        }

        void ShowTab()
        {
            PicksScroller.Visibility = tab == ForYou ? Visibility.Visible : Visibility.Collapsed;
            AlbumsGrid.Visibility = tab == AlbumsTab ? Visibility.Visible : Visibility.Collapsed;
            ArtistsGrid.Visibility = tab == ArtistsTab ? Visibility.Visible : Visibility.Collapsed;
            PlaylistsHost.Visibility = tab == PlaylistsTab ? Visibility.Visible : Visibility.Collapsed;
            if (tab == PlaylistsTab) playlists.Activate(); else playlists.Deactivate();
            Render();
        }

        void Retry()
        {
            if (vm == null) return;
            if (tab == PlaylistsTab) playlists.Activate();
            else if (tab == ForYou) _ = vm.LoadPicksAsync();
            else if (tab == AlbumsTab) _ = vm.Albums.LoadMoreAsync();
            else _ = vm.Artists.LoadMoreAsync();
        }

        void Render()
        {
            if (vm == null) return;
            bool loading, hasItems;
            string error, empty = null;
            if (tab == PlaylistsTab)
            {
                // the playlists view shows its own spinner, errors and empty note
                Busy.Visibility = Visibility.Collapsed;
                Problem.Visibility = Visibility.Collapsed;
                Empty.Visibility = Visibility.Collapsed;
                return;
            }
            if (tab == ForYou)
            {
                loading = vm.PicksLoading;
                hasItems = vm.Picks != null && vm.Picks.Count > 0;
                error = vm.PicksError;
                if (vm.Picks != null && !hasItems && !loading && error == null) empty = MusicLogic.NoPicks;
            }
            else if (tab == AlbumsTab)
            {
                loading = vm.Albums.Loading; hasItems = albums.Count > 0; error = vm.Albums.Error;
                if (vm.Albums.IsEmpty) empty = MusicLogic.NoAlbums;
            }
            else
            {
                loading = vm.Artists.Loading; hasItems = artists.Count > 0; error = vm.Artists.Error;
                if (vm.Artists.IsEmpty) empty = MusicLogic.NoArtists;
            }
            Busy.Visibility = loading && !hasItems ? Visibility.Visible : Visibility.Collapsed;
            if (error != null)
            {
                Problem.Message = error;
                Problem.Visibility = Visibility.Visible;
            }
            else Problem.Visibility = Visibility.Collapsed;
            Empty.Text = empty ?? "";
            Empty.Visibility = empty != null ? Visibility.Visible : Visibility.Collapsed;
        }

        void BuildPicks()
        {
            PicksBody.Children.Clear();
            if (vm.Picks == null) return;
            foreach (var row in vm.Picks)
            {
                var section = new SectionRow { Title = row.Title };
                var stack = HomeBlocks.RowStack();
                foreach (var a in row.Items) stack.Children.Add(new MusicTile(MusicTileItem.Album(a), OnTile));
                section.Content = HomeBlocks.Scroller(stack);
                PicksBody.Children.Add(section);
            }
            if (tab == ForYou) FocusFirstOnce();
        }

        void OnTile(MusicTileItem item)
        {
            if (item.Round) ShellPage.Current?.Go(RouteTable.ArtistDetail, item.Id);
            else ShellPage.Current?.Go(RouteTable.AlbumDetail, item.Id);
        }

        void OnAlbumContainer(ListViewBase sender, ContainerContentChangingEventArgs args)
        {
            Bind(args);
            if (vm != null && vm.Albums.NeedsMore(args.ItemIndex)) _ = vm.Albums.LoadMoreAsync();
        }

        void OnArtistContainer(ListViewBase sender, ContainerContentChangingEventArgs args)
        {
            Bind(args);
            if (vm != null && vm.Artists.NeedsMore(args.ItemIndex)) _ = vm.Artists.LoadMoreAsync();
        }

        void Bind(ContainerContentChangingEventArgs args)
        {
            if (args.InRecycleQueue) return;
            if (args.ItemContainer.ContentTemplateRoot is MusicTile tile && args.Item is MusicTileItem item)
            {
                tile.Set(item);
                tile.Chosen -= OnTile;
                tile.Chosen += OnTile;
            }
        }

        void FocusFirstOnce()
        {
            if (focusedOnce) return;
            var idle = Dispatcher.RunIdleAsync(a =>
            {
                if (focusedOnce) return;
                if (tab == ForYou)
                {
                    if (PicksBody.Children.Count > 0 && FirstTileIn(PicksBody) is MusicTile first) focusedOnce = first.Focus();
                    return;
                }
                var grid = tab == AlbumsTab ? AlbumsGrid : ArtistsGrid;
                if (grid.ContainerFromIndex(0) is GridViewItem item && item.ContentTemplateRoot is MusicTile tile) focusedOnce = tile.Focus();
            });
        }

        static MusicTile FirstTileIn(DependencyObject root)
        {
            var count = Windows.UI.Xaml.Media.VisualTreeHelper.GetChildrenCount(root);
            for (var i = 0; i < count; i++)
            {
                var child = Windows.UI.Xaml.Media.VisualTreeHelper.GetChild(root, i);
                if (child is MusicTile t) return t;
                var deeper = FirstTileIn(child);
                if (deeper != null) return deeper;
            }
            return null;
        }
    }
}
