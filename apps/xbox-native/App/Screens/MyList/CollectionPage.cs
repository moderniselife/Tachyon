using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.Player;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.ListScreens
{
    /// <summary>One collection (CollectionScreen in Android's Screens2.kt): its titles, with Play all and Shuffle. The parameter is the collection's id.</summary>
    public sealed partial class CollectionPage : Page
    {
        readonly PosterGrid grid = new PosterGrid();
        readonly TextBlock name = new TextBlock { Text = "Collection", Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush") };
        readonly TextBlock about = new TextBlock { Style = RequestUi.Res<Style>("MetaStyle"), TextWrapping = TextWrapping.WrapWholeWords, MaxWidth = 1200, HorizontalAlignment = HorizontalAlignment.Left, Visibility = Visibility.Collapsed };
        Button playAll;
        CollectionVm vm;

        public CollectionPage()
        {
            NavigationCacheMode = NavigationCacheMode.Enabled;
            grid.EmptyText = "This collection is empty.";
            playAll = RequestUi.Pill("Play all", () => Play(false));
            var shuffle = RequestUi.Pill("Shuffle", () => Play(true), false);
            var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, Margin = new Thickness(0, 8, 0, 0) };
            buttons.Children.Add(playAll);
            buttons.Children.Add(shuffle);
            var header = new StackPanel { Spacing = 8 };
            header.Children.Add(name);
            header.Children.Add(about);
            header.Children.Add(buttons);
            grid.Header = header;
            grid.Chosen += item => Chips.OpenTitle(item.Id);
            Content = grid;
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            var id = e.Parameter as string;
            if (vm != null && vm.CollectionId == id) return; // coming back: everything is as it was
            if (vm != null) vm.PropertyChanged -= OnVm;
            vm = new CollectionVm(AppSession.Api, id);
            vm.PropertyChanged += OnVm;
            name.Text = "Collection";
            about.Visibility = Visibility.Collapsed;
            grid.Bind(vm.Titles);
            _ = vm.StartAsync();
            var idle = Dispatcher.RunIdleAsync(a => playAll.Focus(FocusState.Programmatic));
        }

        void OnVm(object sender, PropertyChangedEventArgs e)
        {
            var info = vm.Info;
            if (info == null) return;
            name.Text = info.Name;
            about.Text = info.Description ?? "";
            about.Visibility = string.IsNullOrWhiteSpace(info.Description) ? Visibility.Collapsed : Visibility.Visible;
        }

        void Play(bool shuffle) => ShellPage.Current?.Go(RouteTable.Player, new PlayerArgs { Queue = vm.Queue(shuffle) });
    }
}
