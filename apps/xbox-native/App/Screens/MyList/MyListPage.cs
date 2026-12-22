using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Home;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.ListScreens
{
    /// <summary>
    /// My List (WatchlistScreen and My Stuff's rows in Android's Screens2.kt and NewHot.kt): what the profile saved as a grid,
    /// with the titles it is waiting for the library to get ("Coming to My List") and what it loved above.
    /// </summary>
    public sealed partial class MyListPage : Page
    {
        readonly PosterGrid grid = new PosterGrid();
        readonly StackPanel header = new StackPanel { Spacing = 8 };
        MyListVm vm;

        public MyListPage()
        {
            NavigationCacheMode = NavigationCacheMode.Enabled;
            grid.EmptyText = "Nothing saved yet. Press My List on any title's page to keep it here.";
            grid.Header = header;
            grid.Chosen += item => Chips.OpenTitle(item.Id);
            Content = grid;
        }

        protected override async void OnNavigatedTo(NavigationEventArgs e)
        {
            if (vm != null) return; // coming back: everything is as it was
            vm = new MyListVm(AppSession.Api);
            grid.Bind(vm.Saved);
            BuildHeader();
            await vm.StartAsync();
            BuildHeader();
        }

        void BuildHeader()
        {
            header.Children.Clear();
            header.Children.Add(new TextBlock { Text = "My List", Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), Margin = new Thickness(0, 0, 0, 12) });
            if (vm.Waiting.Count > 0)
            {
                var section = new SectionRow { Title = "Coming to My List", Margin = new Thickness(-RequestUi.Gutter, 0, -RequestUi.Gutter, 0) };
                var stack = HomeBlocks.RowStack();
                foreach (var w in vm.Waiting)
                {
                    var item = w;
                    var card = new WaitingCard(item.Title, item.Year, RequestUi.Img(item.Poster, 400));
                    card.Click += (s, a) => RequestUi.OpenTmdb(item.MediaType, item.TmdbId);
                    stack.Children.Add(card);
                }
                section.Content = HomeBlocks.Scroller(stack);
                header.Children.Add(section);
            }
            if (vm.Loved.Count > 0)
            {
                var section = new SectionRow { Title = "Loved", Margin = new Thickness(-RequestUi.Gutter, 0, -RequestUi.Gutter, 0) };
                var stack = HomeBlocks.RowStack();
                foreach (var c in vm.Loved)
                {
                    var item = CardItem.Poster(c);
                    var card = new PosterCard { Title = item.Title, Meta = item.Meta, ImageUrl = item.ImageUrl, Bg = item.Bg, Badge = item.Badge };
                    var id = c.Id;
                    card.Click += (s, a) => Chips.OpenTitle(id);
                    stack.Children.Add(card);
                }
                section.Content = HomeBlocks.Scroller(stack);
                header.Children.Add(section);
            }
            if (vm.Waiting.Count > 0 || vm.Loved.Count > 0)
                header.Children.Add(new TextBlock { Text = "Saved", Style = RequestUi.Res<Style>("RowTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush") });
        }
    }
}
