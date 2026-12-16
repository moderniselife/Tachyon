using System;
using System.Collections.ObjectModel;
using System.Collections.Specialized;
using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LibraryScreens;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.ListScreens
{
    /// <summary>
    /// A grid of posters that loads more as the end comes into view, with a header and the usual spinner, error and empty
    /// words below (the grid of LibraryPage). My List and a collection show their titles in one.
    /// </summary>
    public sealed partial class PosterGrid : UserControl
    {
        readonly ObservableCollection<CardItem> cards = new ObservableCollection<CardItem>();
        TitleListVm vm;
        bool focusedOnce;

        public PosterGrid()
        {
            InitializeComponent();
            Cards.ItemsSource = cards;
            Problem.Retry += (s, e) => _ = vm?.LoadMoreAsync();
        }

        /// <summary>What sits above the first poster.</summary>
        public UIElement Header { set => HeaderHost.Content = value; }

        /// <summary>What the grid says when there is nothing in it.</summary>
        public string EmptyText { set => Empty.Text = value ?? ""; }

        /// <summary>A poster was chosen.</summary>
        public event Action<CardItem> Chosen;

        public void Bind(TitleListVm list)
        {
            if (vm != null)
            {
                vm.Items.CollectionChanged -= OnItems;
                vm.PropertyChanged -= OnVm;
            }
            vm = list;
            cards.Clear();
            focusedOnce = false;
            if (vm == null) return;
            vm.Items.CollectionChanged += OnItems;
            vm.PropertyChanged += OnVm;
            foreach (var c in vm.Items) cards.Add(CardItem.Poster(c));
            Render();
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
            Busy.Visibility = vm.Loading ? Visibility.Visible : Visibility.Collapsed;
            if (vm.Error != null)
            {
                Problem.Message = vm.Error;
                Problem.Visibility = Visibility.Visible;
            }
            else Problem.Visibility = Visibility.Collapsed;
            Empty.Visibility = vm.IsEmpty ? Visibility.Visible : Visibility.Collapsed;
        }

        void OnCardClick(object sender, RoutedEventArgs e)
        {
            if (((FrameworkElement)sender).DataContext is CardItem item) Chosen?.Invoke(item);
        }

        void OnContainerContentChanging(ListViewBase sender, ContainerContentChangingEventArgs args)
        {
            if (vm != null && vm.NeedsMore(args.ItemIndex)) _ = vm.LoadMoreAsync();
        }

        /// <summary>Puts focus on the first poster (false when there is none yet).</summary>
        public bool FocusFirstCard()
        {
            if (Cards.ContainerFromIndex(0) is GridViewItem item && item.ContentTemplateRoot is PosterCard card) return card.Focus();
            return false;
        }
    }
}
