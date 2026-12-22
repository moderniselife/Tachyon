using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Home;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.ListScreens
{
    /// <summary>Playlists (PlaylistsScreen in Android's Screens2.kt): the profile's playlists, and a button to make a new one.</summary>
    public sealed partial class PlaylistsPage : Page
    {
        readonly StackPanel body = new StackPanel { Spacing = 28, Padding = new Thickness(0, 24, 0, 120) };
        readonly StackPanel results = new StackPanel { Spacing = 16 };
        PlaylistsVm vm;

        public PlaylistsPage()
        {
            NavigationCacheMode = NavigationCacheMode.Disabled;
            var head = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 32, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            head.Children.Add(new TextBlock { Text = "Playlists", Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), VerticalAlignment = VerticalAlignment.Center });
            head.Children.Add(RequestUi.Pill("New playlist", OnNew, false));
            body.Children.Add(head);
            body.Children.Add(results);
            Content = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle"), Content = body };
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            vm = new PlaylistsVm(AppSession.Api);
            vm.PropertyChanged += OnVm;
            Render();
            _ = vm.StartAsync();
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            if (vm != null) vm.PropertyChanged -= OnVm;
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        async void OnNew()
        {
            var name = await TDialog.PromptAsync("New playlist", "Give it a name. Add titles to it from their pages.", "Name", "Create");
            if (string.IsNullOrWhiteSpace(name)) return;
            var id = await vm.CreateAsync(name);
            if (id != null) ShellPage.Current?.Go(RouteTable.PlaylistDetail, id);
        }

        void Render()
        {
            results.Children.Clear();
            if (vm.Playlists == null)
            {
                if (vm.Error != null)
                {
                    var view = new ErrorView { Message = vm.Error, Height = 200, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
                    view.Retry += (s, e) => _ = vm.StartAsync();
                    results.Children.Add(view);
                }
                else results.Children.Add(new Grid { Height = 160, Children = { new Spinner() } });
                return;
            }
            if (vm.Error != null) results.Children.Add(RequestUi.Note(vm.Error));
            if (vm.Playlists.Count == 0)
            {
                results.Children.Add(RequestUi.Note("No playlists yet. Make one, or add a title to a playlist from its page."));
                return;
            }
            var flow = new FlowPanel { HorizontalGap = 28, VerticalGap = 36, Margin = new Thickness(RequestUi.Gutter, 8, RequestUi.Gutter, 0) };
            foreach (var p in vm.Playlists)
            {
                var id = p.Id;
                var card = new MosaicCard(p.Name, ListsLogic.PlaylistLine(p.Count, p.DurationMs), p.Art);
                card.Click += (s, e) => ShellPage.Current?.Go(RouteTable.PlaylistDetail, id);
                flow.Children.Add(card);
            }
            results.Children.Add(flow);
        }
    }
}
