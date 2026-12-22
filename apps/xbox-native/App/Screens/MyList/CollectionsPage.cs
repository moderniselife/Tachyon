using System;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Home;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.ListScreens
{
    /// <summary>
    /// Collections (CollectionsScreen in Android's Screens2.kt): the streaming charts on top, then the collections, found by
    /// name and sorted biggest first or A to Z.
    /// </summary>
    public sealed partial class CollectionsPage : Page
    {
        readonly StackPanel body = new StackPanel { Spacing = 28, Padding = new Thickness(0, 24, 0, 120) };
        readonly StackPanel charts = new StackPanel { Spacing = 20 };
        readonly StackPanel sortRow = new StackPanel();
        readonly StackPanel results = new StackPanel { Spacing = 16 };
        readonly TextBox box = new TextBox
        {
            PlaceholderText = "Find a collection: Marvel, Harry Potter…", FontSize = 30, MinHeight = 72, Width = 1100, HorizontalAlignment = HorizontalAlignment.Left,
            IsSpellCheckEnabled = false, IsTextPredictionEnabled = false, VerticalContentAlignment = VerticalAlignment.Center,
        };
        CollectionsVm vm;
        string shownCharts;

        public CollectionsPage()
        {
            NavigationCacheMode = NavigationCacheMode.Enabled;
            body.Children.Add(new TextBlock { Text = "Collections", Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) });
            body.Children.Add(charts);

            Windows.UI.Xaml.Automation.AutomationProperties.SetName(box, "Find a collection");
            box.TextChanged += (s, e) => { if (vm != null && string.IsNullOrWhiteSpace(box.Text)) _ = vm.SearchAsync(""); };
            box.KeyDown += OnBoxKeyDown;
            var go = RequestUi.Pill("Search", () => { if (vm != null) _ = vm.SearchAsync(box.Text); }, false);
            var bar = new Grid { Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0), ColumnSpacing = 16 };
            bar.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            bar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            bar.Children.Add(box);
            Grid.SetColumn(go, 1);
            bar.Children.Add(go);
            body.Children.Add(bar);

            sortRow.Children.Add(Chips.Make("size", "Biggest first", true, (s, e) => _ = vm?.SortByNameAsync(false)));
            sortRow.Children.Add(Chips.Make("name", "A to Z", false, (s, e) => _ = vm?.SortByNameAsync(true)));
            body.Children.Add(RequestUi.Pad(Chips.Scroller(sortRow)));
            body.Children.Add(results);
            Content = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle"), Content = body };
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            if (vm != null) return; // coming back: everything is as it was
            vm = new CollectionsVm(AppSession.Api);
            vm.PropertyChanged += OnVm;
            Render();
            _ = vm.StartAsync();
        }

        void OnBoxKeyDown(object sender, KeyRoutedEventArgs e)
        {
            if (e.Key == VirtualKey.Enter && vm != null) { e.Handled = true; _ = vm.SearchAsync(box.Text); }
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        void Render()
        {
            Chips.Select(sortRow, vm.ByName ? "name" : "size");

            // the charts are rebuilt only when they change (they are tall, and rebuilding drops the D-pad)
            var signature = string.Join(",", vm.ChartsShown.Select(c => c.Id));
            if (signature != shownCharts)
            {
                shownCharts = signature;
                charts.Children.Clear();
                foreach (var c in vm.ChartsShown) charts.Children.Add(HomeBlocks.ChartRow(c, null));
            }

            results.Children.Clear();
            if (vm.Collections == null)
            {
                if (vm.Error != null) results.Children.Add(Problem(vm.Error));
                else results.Children.Add(new Grid { Height = 160, Children = { new Spinner() } });
            }
            else
            {
                if (vm.Error != null) results.Children.Add(Problem(vm.Error));
                if (vm.Collections.Count == 0)
                    results.Children.Add(RequestUi.Note(ListsLogic.EmptyCollections(vm.Query)));
                else
                {
                    var flow = new FlowPanel { HorizontalGap = 28, VerticalGap = 36, Margin = new Thickness(RequestUi.Gutter, 8, RequestUi.Gutter, 0) };
                    foreach (var c in vm.Collections)
                    {
                        var id = c.Id;
                        var card = new MosaicCard(c.Name, ListsLogic.CollectionLine(c), c.Art);
                        card.Click += (s, e) => ShellPage.Current?.Go(RouteTable.CollectionDetail, id);
                        flow.Children.Add(card);
                    }
                    results.Children.Add(flow);
                }
            }
        }

        UIElement Problem(string message)
        {
            var view = new ErrorView { Message = message, Height = 200, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            view.Retry += (s, e) => _ = vm.RefreshAsync();
            return view;
        }
    }
}
