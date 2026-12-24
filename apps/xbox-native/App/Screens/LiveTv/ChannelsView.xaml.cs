using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.Collections.Specialized;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.LibraryScreens;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.LiveScreens
{
    /// <summary>
    /// Live TV's channel list (ChannelsTab in Android's LiveScreens.kt): the networks as chips and a card per
    /// channel with its logo, what is on now (with how far through) and what is next. Press A on a card to watch it.
    /// The page's search box (<see cref="SetQuery"/>) narrows it. Channels load a page at a time as the end comes into view, and now and next refresh every minute.
    /// </summary>
    public sealed partial class ChannelsView : UserControl
    {
        readonly ObservableCollection<ChannelRow> rows = new ObservableCollection<ChannelRow>();
        readonly List<ChannelRow> all = new List<ChannelRow>();
        readonly StackPanel networkRow = new StackPanel();
        readonly DispatcherTimer refresh = new DispatcherTimer { Interval = TimeSpan.FromSeconds(60) };
        LiveChannelsVm vm;
        string networksBuiltFor;
        string pendingQuery = "";
        bool focusedOnce;

        public ChannelsView()
        {
            InitializeComponent();
            RowList.ItemsSource = rows;
            NetworkChips.Content = Chips.Scroller(networkRow);
            Problem.Retry += (s, e) => { var _ = vm.ReloadAsync(); };
            refresh.Tick += (s, e) => { var _ = vm?.RefreshAsync(); };
        }

        /// <summary>Starts loading (once). Later calls just bring now and next up to date.</summary>
        public void Start(ApiClient api)
        {
            if (vm != null) { var _ = vm.RefreshAsync(); return; }
            vm = new LiveChannelsVm(api);
            vm.Items.CollectionChanged += OnItems;
            vm.PropertyChanged += OnVm;
            vm.ChannelsUpdated += OnUpdated;
            Render();
            var start = vm.StartAsync();
            if (!string.IsNullOrEmpty(pendingQuery)) { var q = vm.SetQueryAsync(pendingQuery); }
        }

        /// <summary>Narrows the list to channels whose name or number has these words (the page's search box); "" shows them all.</summary>
        public void SetQuery(string q)
        {
            pendingQuery = (q ?? "").Trim();
            if (vm != null) { var _ = vm.SetQueryAsync(pendingQuery); }
        }

        /// <summary>"10,174 channels" (those matching the search while searching); "" until the first page is in.</summary>
        public string Summary => vm == null || vm.Loading && vm.Items.Count == 0 ? "" : LiveLogic.ChannelCountLabel(vm.Total);
        public event EventHandler SummaryChanged;

        /// <summary>The minute timer runs only while the page is open.</summary>
        public void Resume() { refresh.Start(); }
        public void Pause() { refresh.Stop(); }

        public bool FocusFirst()
        {
            if (RowList.ContainerFromIndex(0) is ListViewItem item && item.ContentTemplateRoot is Grid g)
            {
                var card = g.Children.OfType<Button>().FirstOrDefault();
                if (card != null) return card.Focus(FocusState.Programmatic);
            }
            return false;
        }

        void OnItems(object sender, NotifyCollectionChangedEventArgs e)
        {
            if (e.Action == NotifyCollectionChangedAction.Add)
            {
                foreach (Channel c in e.NewItems) { var r = new ChannelRow(c); all.Add(r); rows.Add(r); }
                if (!focusedOnce && rows.Count > 0 && string.IsNullOrEmpty(pendingQuery))
                {
                    focusedOnce = true;
                    var idle = Dispatcher.RunIdleAsync(a => FocusFirst());
                }
            }
            else if (e.Action == NotifyCollectionChangedAction.Reset) { rows.Clear(); all.Clear(); }
            Render();
        }

        void OnUpdated()
        {
            foreach (var r in all) r.Refresh();
            Render();
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        void Render()
        {
            if (vm == null) return;
            Busy.Visibility = vm.Loading || vm.LoadingMore ? Visibility.Visible : Visibility.Collapsed;
            if (vm.Error != null) { Problem.Message = vm.Error; Problem.Visibility = Visibility.Visible; }
            else Problem.Visibility = Visibility.Collapsed;
            var empty = vm.IsEmpty;
            Empty.Visibility = empty ? Visibility.Visible : Visibility.Collapsed;
            Empty.Text = string.IsNullOrWhiteSpace(vm.Query) ? "No channels yet. Add a tuner on your server." : "No channel matches \"" + vm.Query.Trim() + "\".";
            NoticeText.Text = vm.Notice ?? "";
            NoticeText.Visibility = vm.Notice == null ? Visibility.Collapsed : Visibility.Visible;
            BuildNetworks();
            SummaryChanged?.Invoke(this, EventArgs.Empty);
        }

        void BuildNetworks()
        {
            var signature = string.Join(",", vm.Networks.Select(n => n.Id));
            if (signature != networksBuiltFor)
            {
                networksBuiltFor = signature;
                networkRow.Children.Clear();
                if (vm.Networks.Count > 1)
                {
                    networkRow.Children.Add(Chips.Make("", "All", vm.Network == null, OnNetworkChip));
                    foreach (var n in vm.Networks) networkRow.Children.Add(Chips.Make(n.Id, n.Name, vm.Network == n.Id, OnNetworkChip));
                }
                NetworkChips.Visibility = vm.Networks.Count > 1 ? Visibility.Visible : Visibility.Collapsed;
            }
            Chips.Select(networkRow, vm.Network ?? "");
        }

        void OnNetworkChip(object sender, RoutedEventArgs e)
        {
            var id = (string)((FrameworkElement)sender).Tag;
            var _ = vm.ChooseNetworkAsync(string.IsNullOrEmpty(id) ? null : id);
        }

        void OnCardClick(object sender, RoutedEventArgs e)
        {
            if (((FrameworkElement)sender).DataContext is ChannelRow row) LiveFormat.Watch(row.Id);
        }

        void OnFavClick(object sender, RoutedEventArgs e)
        {
            if (((FrameworkElement)sender).DataContext is ChannelRow row) { var _ = vm.ToggleFavouriteAsync(row.Channel); }
        }

        void OnContainerContentChanging(ListViewBase sender, ContainerContentChangingEventArgs args)
        {
            if (vm != null && vm.NeedsMore(args.ItemIndex)) { var _ = vm.LoadMoreAsync(); }
        }
    }
}
