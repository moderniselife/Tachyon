using System.Linq;
using System.Threading.Tasks;
using Tachyon.Core.Design;
using Xunit;

namespace Tachyon.Core.Tests.Design
{
    public class ShellNavTests
    {
        static ShellFeatures Server() => new ShellFeatures
        {
            LiveEnabled = true,
            RequestsEnabled = true,
            Libraries =
            {
                new ShellLibrary { Id = "s", Name = "TV", Kind = "shows" },
                new ShellLibrary { Id = "m", Name = "Films", Kind = "movies" },
                new ShellLibrary { Id = "a", Name = "Anime", Kind = "anime" },
                new ShellLibrary { Id = "mu", Name = "Music", Kind = "music" },
                new ShellLibrary { Id = "p", Name = "Photos", Kind = "photos" },
                new ShellLibrary { Id = "b", Name = "Books", Kind = "books" },
            },
        };

        [Fact]
        public void TopBarListsThePlacesInOrder()
        {
            var labels = ShellNav.TopBar(Server()).Select(i => i.Label).ToArray();
            Assert.Equal(new[] { "Search", "Home", "Shows", "Movies", "Live TV", "New & Hot", "My List", "Browse" }, labels);
        }

        [Fact]
        public void TopBarLeavesOutWhatTheServerLacks()
        {
            var labels = ShellNav.TopBar(new ShellFeatures()).Select(i => i.Label).ToArray();
            Assert.Equal(new[] { "Search", "Home", "New & Hot", "My List", "Browse" }, labels);
            Assert.Equal(labels.Length, ShellNav.TopBar(null).Count);
        }

        [Fact]
        public void TheCurrentPageLightsExactlyOneItem()
        {
            var bar = ShellNav.TopBar(Server());
            string Lit(NavTarget t) => string.Join(",", bar.Where(i => i.IsSelected(t)).Select(i => i.Label));
            Assert.Equal("Home", Lit(new NavTarget(NavRoutes.Home)));
            Assert.Equal("Shows", Lit(new NavTarget(NavRoutes.Library, "s")));
            Assert.Equal("Movies", Lit(new NavTarget(NavRoutes.Library, "m")));
            Assert.Equal("My List", Lit(new NavTarget(NavRoutes.Watchlist)));
            Assert.Equal("Search", Lit(new NavTarget(NavRoutes.Search)));
        }

        [Fact]
        public void BrowseStaysDarkOnACategoryPage()
        {
            var bar = ShellNav.TopBar(Server());
            Assert.DoesNotContain(bar, i => i.IsSelected(new NavTarget(NavRoutes.Category, "c1")));
        }

        [Fact]
        public void BrowseIsLitForPagesUnderIt()
        {
            var bar = ShellNav.TopBar(Server());
            var browse = bar.Single(i => i.IsBrowse);
            Assert.True(browse.IsSelected(new NavTarget(NavRoutes.Browse)));
            Assert.True(browse.IsSelected(new NavTarget(NavRoutes.Library, "a")));
            Assert.True(browse.IsSelected(new NavTarget(NavRoutes.Collections)));
            Assert.True(browse.IsSelected(new NavTarget(NavRoutes.Music, "mu")));
            Assert.False(browse.IsSelected(new NavTarget(NavRoutes.Library, "s")));
            Assert.False(browse.IsSelected(new NavTarget(NavRoutes.Title, "x")));
            Assert.False(browse.IsSelected(new NavTarget(NavRoutes.Player)));
            Assert.False(browse.IsSelected(null));
        }

        [Fact]
        public void BrowseRowsFollowTheTvList()
        {
            var rows = ShellNav.Browse(Server());
            Assert.Equal(new[] { "Join a watch party", "Anime", "Music", "Watchlist", "Collections", "Playlists", "Recordings", "Photos", "Books", "Requests", "Downloads", "Settings" },
                rows.Select(r => r.Label).ToArray());
            Assert.Equal(new NavTarget(NavRoutes.Library, "a"), rows[1].Target);
            Assert.Equal(NavRoutes.JoinParty, rows[0].Target.Route);
        }

        [Fact]
        public void BrowseHidesRecordingsAndRequestsWhenOff()
        {
            var labels = ShellNav.Browse(new ShellFeatures()).Select(r => r.Label).ToArray();
            Assert.Equal(new[] { "Join a watch party", "Watchlist", "Collections", "Playlists", "Downloads", "Settings" }, labels);
        }

        [Fact]
        public void BrowseHasEveryLibraryTheBarDoesNot()
        {
            // films, films in 4K, then shows: the bar takes the first of each, so the 4K library must be here
            var f = new ShellFeatures { YouTubeEnabled = true, Libraries = {
                new ShellLibrary { Id = "m", Name = "Films", Kind = "movies" },
                new ShellLibrary { Id = "4k", Name = "Films 4K", Kind = "movies" },
                new ShellLibrary { Id = "s", Name = "TV", Kind = "shows" },
            } };
            var rows = ShellNav.Browse(f);
            Assert.Equal(new[] { "4k" }, rows.Where(r => r.Target.Route == NavRoutes.Library).Select(r => r.Target.Arg).ToArray());
            Assert.Contains(rows, r => r.Target.Route == NavRoutes.YouTube);
        }

        [Fact]
        public async Task TheServerSaysWhichPlacesShow()
        {
            var net = new StubHandler()
                .Json("[{\"id\":\"1\",\"name\":\"Movies\",\"kind\":\"movies\",\"count\":3,\"countLabel\":\"3 films\"},{\"id\":\"2\",\"name\":\"Shows\",\"kind\":\"shows\",\"count\":3,\"countLabel\":\"\"}]")
                .Json("{\"enabled\":true,\"canPlay\":true,\"canRecord\":true}")
                .Json("{\"enabled\":true,\"canRequest\":true}")
                .Json("{\"enabled\":true,\"restricted\":true}");
            var f = await ShellFeatures.LoadAsync(Make.Api(net));
            Assert.Equal(new[] { "Search", "Home", "Shows", "Movies", "Live TV", "New & Hot", "My List", "Browse" }, ShellNav.TopBar(f).Select(i => i.Label).ToArray());
            Assert.True(f.RequestsEnabled);
            Assert.False(f.YouTubeEnabled);   // on, but not for this profile
        }

        [Fact]
        public async Task OnePartFailingKeepsTheRestAndWhatWasKnown()
        {
            var net = new StubHandler()
                .Json("{}", System.Net.HttpStatusCode.InternalServerError)
                .Json("{\"enabled\":true}")
                .Json("{}", System.Net.HttpStatusCode.NotFound)
                .Json("{\"enabled\":true}");
            var before = Server();
            var f = await ShellFeatures.LoadAsync(Make.Api(net), before);
            Assert.True(f.LiveEnabled);
            Assert.True(f.YouTubeEnabled);
            Assert.Equal(before.Libraries.Count, f.Libraries.Count);
            Assert.False(f.Same(before));
            Assert.True(before.Same(Server()));
        }

        [Fact]
        public void SignInTitleAndPlayerHaveNoBar()
        {
            Assert.False(ShellNav.HasChrome(NavRoutes.Auth));
            Assert.False(ShellNav.HasChrome(NavRoutes.Title));
            Assert.False(ShellNav.HasChrome(NavRoutes.Player));
            Assert.True(ShellNav.HasChrome(NavRoutes.Home));
            Assert.True(ShellNav.HasChrome(NavRoutes.Browse));
        }
    }
}
