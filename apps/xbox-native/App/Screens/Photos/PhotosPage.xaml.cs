using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.Collections.Specialized;
using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Automation;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.PhotoScreens
{
    /// <summary>A line in the timeline: a month's name, or up to <see cref="PhotosPage.PerRow"/> photos starting at <see cref="Start"/>.</summary>
    public sealed class PhotoRow
    {
        public string Heading { get; set; }
        public int Start { get; set; }
        public int Count { get; set; }
    }

    /// <summary>What the viewer needs: the timeline (so it can carry on into pages the grid has not loaded) and where to start.</summary>
    public sealed class PhotoViewerArgs
    {
        public PhotosVm Vm { get; set; }
        public int Index { get; set; }
        public bool Slideshow { get; set; }
    }

    /// <summary>
    /// A photos library as a timeline: squares under a heading for each month, loading more as the end comes into view
    /// (PhotosScreen in Android's MediaScreens.kt). The parameter is the library id. A photo opens the full-screen viewer.
    /// </summary>
    public sealed partial class PhotosPage : Page
    {
        public const int PerRow = 8;
        const double Cell = 206;
        const double Gap = 8;

        readonly ObservableCollection<PhotoRow> rows = new ObservableCollection<PhotoRow>();
        readonly HashSet<int> headed = new HashSet<int>();
        readonly Dictionary<int, Button> cells = new Dictionary<int, Button>();
        PhotosVm vm;
        PhotoViewerArgs viewing;
        int built;
        bool focusedOnce;

        public PhotosPage()
        {
            InitializeComponent();
            NavigationCacheMode = NavigationCacheMode.Enabled;
            Rows.ItemsSource = rows;
            Problem.Retry += (s, e) => _ = vm?.LoadMoreAsync();
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            var id = e.Parameter as string;
            if (vm != null && vm.LibraryId == id)
            {
                // back from the viewer: put the D-pad on the last picture seen
                if (viewing != null) { var at = viewing.Index; viewing = null; var idle = Dispatcher.RunIdleAsync(a => FocusPhoto(at)); }
                return;
            }
            Detach();
            rows.Clear();
            headed.Clear();
            cells.Clear();
            built = 0;
            focusedOnce = false;
            vm = new PhotosVm(AppSession.Api, id);
            vm.Items.CollectionChanged += OnItems;
            vm.PropertyChanged += OnVm;
            Render();
            _ = vm.StartAsync();
        }

        void Detach()
        {
            if (vm == null) return;
            vm.Items.CollectionChanged -= OnItems;
            vm.PropertyChanged -= OnVm;
        }

        void OnItems(object sender, NotifyCollectionChangedEventArgs e)
        {
            if (e.Action == NotifyCollectionChangedAction.Add) AppendRows();
            Render();
            if (!focusedOnce && rows.Count > 0)
            {
                focusedOnce = true;
                var idle = Dispatcher.RunIdleAsync(a => FocusPhoto(0));
            }
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        void Render()
        {
            if (vm == null) return;
            Busy.Visibility = vm.Loading ? Visibility.Visible : Visibility.Collapsed;
            if (vm.Error != null) { Problem.Message = vm.Error; Problem.Visibility = Visibility.Visible; }
            else Problem.Visibility = Visibility.Collapsed;
            Empty.Visibility = vm.IsEmpty ? Visibility.Visible : Visibility.Collapsed;
        }

        /// <summary>Adds the rows for photos that arrived. A last line that was short is rebuilt, so it fills up.</summary>
        void AppendRows()
        {
            if (rows.Count > 0)
            {
                var last = rows[rows.Count - 1];
                if (last.Heading == null && last.Count < PerRow) { built = last.Start; rows.RemoveAt(rows.Count - 1); }
            }
            var items = vm.Items;
            var headers = PhotoLogic.Headers(items);
            var i = built;
            while (i < items.Count)
            {
                if (headers.TryGetValue(i, out var heading) && headed.Add(i)) rows.Add(new PhotoRow { Heading = heading, Start = i });
                var n = 0;
                while (i + n < items.Count && n < PerRow && (n == 0 || !headers.ContainsKey(i + n))) n++;
                rows.Add(new PhotoRow { Start = i, Count = n });
                i += n;
            }
            built = i;
        }

        void OnContainerContentChanging(ListViewBase sender, ContainerContentChangingEventArgs args)
        {
            if (!(args.Item is PhotoRow row) || !(args.ItemContainer.ContentTemplateRoot is Grid host)) return;
            host.Children.Clear();
            if (row.Heading != null)
            {
                host.Children.Add(new TextBlock
                {
                    Text = row.Heading, Style = (Style)Application.Current.Resources["RowTitleStyle"],
                    Foreground = (Windows.UI.Xaml.Media.Brush)Application.Current.Resources["InkBrush"], Margin = new Thickness(0, 28, 0, 6),
                });
                return;
            }
            var line = new StackPanel { Orientation = Orientation.Horizontal, Spacing = Gap, Margin = new Thickness(0, 0, 0, Gap) };
            for (var k = 0; k < row.Count; k++)
            {
                var index = row.Start + k;
                if (index >= vm.Items.Count) break;
                line.Children.Add(MakeCell(index, vm.Items[index]));
            }
            host.Children.Add(line);
            if (vm.NeedsMore(row.Start + row.Count)) _ = vm.LoadMoreAsync();
        }

        Button MakeCell(int index, PhotoCard photo)
        {
            var s = AppSession.Store.Current;
            var face = new Grid { Width = Cell, Height = Cell };
            face.Children.Add(new ArtBox { ImageUrl = Urls.Media(s.ServerUrl, photo.Thumb, s.Token), Title = "", DecodeWidth = 256 });
            RoundedClip.Apply(face, 8);
            var button = new Button { Style = (Style)Application.Current.Resources["CardButtonStyle"], Width = Cell, Height = Cell, Content = face, Padding = new Thickness(0) };
            AutomationProperties.SetName(button, string.IsNullOrEmpty(photo.Name) ? "Photo" : photo.Name);
            button.Click += (a, b) => Open(index);
            cells[index] = button;
            return button;
        }

        void Open(int index)
        {
            viewing = new PhotoViewerArgs { Vm = vm, Index = index };
            ShellPage.Current.Go(RouteTable.PhotoViewer, viewing);
        }

        /// <summary>Scrolls to a picture and puts focus on it (once its line has been built).</summary>
        void FocusPhoto(int index)
        {
            if (cells.TryGetValue(index, out var b) && b.Focus(FocusState.Programmatic)) return;
            foreach (var r in rows)
            {
                if (r.Heading == null && index >= r.Start && index < r.Start + r.Count)
                {
                    Rows.ScrollIntoView(r);
                    var idle = Dispatcher.RunIdleAsync(a => { if (cells.TryGetValue(index, out var c)) c.Focus(FocusState.Programmatic); });
                    return;
                }
            }
        }
    }
}
