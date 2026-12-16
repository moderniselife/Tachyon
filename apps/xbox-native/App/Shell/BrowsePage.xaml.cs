using System;
using Tachyon.Core.Design;
using Tachyon.XboxNative.Design;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.Shell
{
    /// <summary>
    /// Everything that is not in the top bar (MoreScreen, TV branch, in Root.kt): a watch party,
    /// other libraries, music, Watchlist, Collections, Playlists, Recordings, Photos, Books, Requests,
    /// Downloads. Which rows show follows what the server offers (ShellPage.Features).
    /// </summary>
    public sealed partial class BrowsePage : Page
    {
        public BrowsePage()
        {
            InitializeComponent();
            Loaded += (s, e) => (Rows.Children.Count > 0 ? Rows.Children[0] as Control : null)?.Focus(FocusState.Programmatic);
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            Rows.Children.Clear();
            foreach (var row in ShellNav.Browse(ShellPage.Current?.Features))
                Rows.Children.Add(Tile(row.Label, () => Open(row.Target)));
#if DEBUG
            Rows.Children.Add(Tile("Design gallery (debug)", () => ShellPage.Current.Go(RouteTable.Gallery)));
#endif
        }

        static Button Tile(string label, Action open)
        {
            var b = new Button { Style = (Style)Application.Current.Resources["BrowseTileStyle"], Content = label, HorizontalAlignment = HorizontalAlignment.Stretch };
            b.Click += (s, e) => open();
            return b;
        }

        async void Open(NavTarget target)
        {
            if (target.Route == NavRoutes.JoinParty)
            {
                var code = await TDialog.PromptAsync("Join a watch party", "Type the code your friend gave you.", "Party code", "Join", "Cancel");
                if (!string.IsNullOrEmpty(code)) ShellPage.Current.Go(RouteTable.Party, code);
                return;
            }
            ShellPage.Current.Go(target);
        }
    }
}
