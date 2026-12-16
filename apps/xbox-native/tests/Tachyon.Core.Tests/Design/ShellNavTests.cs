using System.Linq;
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
            Assert.Equal(new[] { "Join a watch party", "Anime", "Music", "Watchlist", "Collections", "Playlists", "Recordings", "Photos", "Books", "Requests", "Downloads" },
                rows.Select(r => r.Label).ToArray());
            Assert.Equal(new NavTarget(NavRoutes.Library, "a"), rows[1].Target);
            Assert.Equal(NavRoutes.JoinParty, rows[0].Target.Route);
        }

        [Fact]
        public void BrowseHidesRecordingsAndRequestsWhenOff()
        {
            var labels = ShellNav.Browse(new ShellFeatures()).Select(r => r.Label).ToArray();
            Assert.Equal(new[] { "Join a watch party", "Watchlist", "Collections", "Playlists", "Downloads" }, labels);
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
