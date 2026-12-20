using System.Linq;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class LibraryTests
    {
        static string Cards(string prefix, int n, string next)
        {
            var items = string.Join(",", Enumerable.Range(1, n).Select(i => "{\"id\":\"" + prefix + i + "\",\"title\":\"" + prefix + i + "\",\"kind\":\"show\"}"));
            return "{\"items\":[" + items + "],\"nextCursor\":" + (next == null ? "null" : "\"" + next + "\"") + "}";
        }

        const string Libs = "[{\"id\":\"l1\",\"name\":\"Shows\",\"kind\":\"shows\",\"count\":9,\"countLabel\":\"9 shows\"},{\"id\":\"l2\",\"name\":\"Films\",\"kind\":\"movies\",\"count\":3,\"countLabel\":\"3 films\"},{\"id\":\"l3\",\"name\":\"Songs\",\"kind\":\"music\"}]";

        [Fact]
        public async Task The_library_list_decodes_and_titles_ask_with_filter_sort_limit_and_cursor()
        {
            var h = new StubHandler().Json(Libs).Json(Cards("a", 2, "c2"));
            var api = Make.Api(h);
            var libs = await api.LibraryListAsync();
            Assert.Equal(3, libs.Count);
            Assert.Equal("9 shows", libs[0].CountLabel);
            var page = await api.LibraryTitlesAsync("l1", "unwatched", "year", "c1", 60);
            Assert.Equal("c2", page.NextCursor);
            Assert.Equal("/api/v1/libraries", h.Requests[0].Uri.AbsolutePath);
            Assert.Equal("/api/v1/libraries/l1/titles", h.Requests[1].Uri.AbsolutePath);
            Assert.Equal("?filter=unwatched&sort=year&limit=60&cursor=c1", h.Requests[1].Uri.Query);
        }

        [Fact]
        public async Task The_first_page_leaves_out_the_cursor()
        {
            var h = new StubHandler().Json(Cards("a", 1, null));
            await Make.Api(h).LibraryTitlesAsync("l1", "all", "title", null);
            Assert.Equal("?filter=all&sort=title&limit=60", h.Requests[0].Uri.Query);
        }

        [Fact]
        public async Task It_pages_to_the_end_and_then_stops_asking()
        {
            var h = new StubHandler().Json(Libs).Json(Cards("a", 60, "c1")).Json(Cards("b", 60, "c2")).Json(Cards("c", 5, null));
            var vm = new LibraryVm(Make.Api(h), "l1");
            await vm.StartAsync();
            Assert.Equal("Shows", vm.Name);
            Assert.Equal(60, vm.Items.Count);
            Assert.False(vm.Done);
            await vm.LoadMoreAsync();
            await vm.LoadMoreAsync();
            Assert.Equal(125, vm.Items.Count);
            Assert.True(vm.Done);
            Assert.Null(vm.Error);
            var asked = h.Requests.Count;
            await vm.LoadMoreAsync(); // nothing left: no request
            Assert.Equal(asked, h.Requests.Count);
            Assert.Equal("cursor=c2", h.Requests.Last().Uri.Query.Split('&').Last());
            Assert.Equal(125, vm.Items.Select(c => c.Id).Distinct().Count());
        }

        [Fact]
        public async Task The_next_page_is_wanted_when_the_last_cards_come_into_view()
        {
            var h = new StubHandler().Json(Libs).Json(Cards("a", 60, "c1"));
            var vm = new LibraryVm(Make.Api(h), "l1");
            await vm.StartAsync();
            Assert.False(vm.NeedsMore(10));
            Assert.True(vm.NeedsMore(48));
            Assert.True(vm.NeedsMore(59));
        }

        [Fact]
        public async Task A_filter_starts_over_from_the_first_page()
        {
            var h = new StubHandler().Json(Libs).Json(Cards("a", 60, "c1")).Json(Cards("u", 2, null));
            var vm = new LibraryVm(Make.Api(h), "l1");
            await vm.StartAsync();
            await vm.ApplyFilter("unwatched");
            Assert.Equal(2, vm.Items.Count);
            Assert.Equal("u1", vm.Items[0].Id);
            Assert.True(vm.Done);
            Assert.Equal("?filter=unwatched&sort=title&limit=60", h.Requests.Last().Uri.Query);
            await vm.ApplySort("year");
            // the same sort again changes nothing
            var n = h.Requests.Count;
            await vm.ApplyFilter("unwatched");
            Assert.Equal(n, h.Requests.Count);
        }

        [Fact]
        public async Task A_failed_page_says_so_and_loads_on_trying_again()
        {
            var h = new StubHandler().Json(Libs).Throw(new System.Net.Http.HttpRequestException("x")).Json(Cards("a", 3, null));
            var vm = new LibraryVm(Make.Api(h), "l1");
            await vm.StartAsync();
            Assert.Equal("Can't reach the server.", vm.Error);
            Assert.Empty(vm.Items);
            Assert.False(vm.Loading);
            Assert.False(vm.IsEmpty);
            await vm.LoadMoreAsync();
            Assert.Null(vm.Error);
            Assert.Equal(3, vm.Items.Count);
        }

        [Fact]
        public async Task A_library_with_nothing_in_it_is_empty_not_loading()
        {
            var h = new StubHandler().Json(Libs).Json(Cards("a", 0, null));
            var vm = new LibraryVm(Make.Api(h), "l1");
            await vm.StartAsync();
            Assert.True(vm.IsEmpty);
        }

        [Fact]
        public async Task Films_have_no_binge_ready_or_returning_chips_and_shows_have_them_all()
        {
            var movies = new LibraryVm(Make.Api(new StubHandler().Json(Libs).Json(Cards("a", 1, null))), "l2");
            await movies.StartAsync();
            Assert.Equal(new[] { "all", "unwatched", "in-progress" }, movies.Filters.Select(f => f.Key));
            var shows = new LibraryVm(Make.Api(new StubHandler().Json(Libs).Json(Cards("a", 1, null))), "l1");
            await shows.StartAsync();
            Assert.Equal(5, shows.Filters.Count());
            Assert.Equal(new[] { "added", "title", "year", "released" }, shows.Sorts.Select(f => f.Key));
        }

        [Fact]
        public async Task The_switcher_lists_only_video_libraries()
        {
            var h = new StubHandler().Json(Libs).Json(Cards("a", 1, null));
            var vm = new LibraryVm(Make.Api(h), "l1");
            await vm.StartAsync();
            Assert.Equal(new[] { "l1", "l2" }, vm.Switcher.Select(l => l.Id));
        }

        [Fact]
        public async Task If_the_library_list_fails_the_titles_still_load()
        {
            var h = new StubHandler().Throw(new System.Net.Http.HttpRequestException("x")).Json(Cards("a", 2, null));
            var vm = new LibraryVm(Make.Api(h), "l1");
            await vm.StartAsync();
            Assert.Null(vm.Name);
            Assert.Equal(2, vm.Items.Count);
            Assert.Null(vm.Error);
        }

        [Fact]
        public async Task A_page_that_was_overtaken_by_a_new_filter_is_dropped()
        {
            var late = new TaskCompletionSource<Page<TitleCard>>();
            var calls = 0;
            var pager = new CursorPager<TitleCard>(cursor =>
            {
                calls++;
                if (calls == 1) return late.Task;
                return Task.FromResult(new Page<TitleCard> { Items = { new TitleCard { Id = "new" } } });
            });
            var first = pager.LoadMoreAsync();
            Assert.True(pager.Loading);
            pager.Reset();
            var second = await pager.LoadMoreAsync();
            Assert.Single(second);
            late.SetResult(new Page<TitleCard> { Items = { new TitleCard { Id = "old" } }, NextCursor = "x" });
            Assert.Null(await first);
            Assert.Equal(new[] { "new" }, pager.Items.Select(i => i.Id));
            Assert.True(pager.Done);
        }

        const string Cats = "{\"groups\":[{\"id\":\"genres\",\"name\":\"Genres\",\"items\":[{\"id\":\"action\",\"name\":\"Action\",\"count\":9},{\"id\":\"zombies\",\"name\":\"Zombies\",\"count\":2}]},{\"id\":\"length\",\"name\":\"How long\",\"items\":[{\"id\":\"under-90\",\"name\":\"Under 90\",\"count\":3}]},{\"id\":\"moods\",\"name\":\"Moods\",\"items\":[{\"id\":\"dark\",\"name\":\"Dark\",\"count\":4}]}]}";

        const string Tree = "{\"parent\":{\"id\":\"thrillers\",\"name\":\"Thrillers\",\"count\":12,\"path\":[]},\"items\":[{\"id\":\"thrillers.kw-heist\",\"name\":\"Heist\",\"count\":6,\"hasChildren\":true,\"path\":[]}],\"nextCursor\":null}";

        [Fact]
        public async Task The_category_sheet_drills_into_sub_categories_and_a_picked_one_is_named_by_its_path()
        {
            var h = new StubHandler().Json(Tree).Json(Tree);
            var api = Make.Api(h);
            var sheet = new CategorySheetVm(api);
            await sheet.OpenAsync("thrillers", "Thrillers");
            Assert.Equal("/api/v1/categories/tree", h.Requests[0].Uri.AbsolutePath);
            Assert.Contains("parent=thrillers", h.Requests[0].Uri.Query);
            Assert.Equal("thrillers.kw-heist", sheet.Level.Single().Id);
            Assert.True(sheet.Level.Single().HasChildren);
            Assert.Equal(12, sheet.AllOfCount);
            await sheet.GoToAsync(0);
            Assert.Empty(sheet.Trail);
            Assert.Equal("Thrillers", (await api.CategoryNameAsync("thrillers")));
        }

        [Fact]
        public async Task Category_pills_are_genres_moods_and_places_and_several_can_be_picked()
        {
            var h = new StubHandler().Json(Libs).Json(Cards("a", 3, null)).Json(Cats).Json(Cards("z", 1, null)).Json(Cards("d", 1, null)).Json(Cards("all", 2, null));
            var vm = new LibraryVm(Make.Api(h), "l2");
            await vm.StartAsync();
            await vm.LoadPillsAsync();
            Assert.Equal("/api/v1/categories", h.Requests[2].Uri.AbsolutePath);
            Assert.Equal("?kind=movies", h.Requests[2].Uri.Query);
            Assert.Equal(new[] { "action", "zombies", "dark" }, vm.Pills.Select(p => p.Id).ToArray());
            await vm.ToggleCategory("zombies");
            Assert.Equal("?filter=all&sort=title&limit=60&categories=zombies", h.Requests[3].Uri.Query);
            Assert.Single(vm.Items); // the list started over
            await vm.ToggleCategory("dark");
            Assert.Equal("?filter=all&sort=title&limit=60&categories=zombies%2Cdark", h.Requests[4].Uri.Query);
            await vm.ClearCategories();
            Assert.Empty(vm.Categories);
            Assert.DoesNotContain("categories", h.Requests[5].Uri.Query);
            Assert.Equal(2, vm.Items.Count);
        }

        [Fact]
        public void Picking_a_pill_twice_takes_it_away_and_the_ids_go_to_the_server_comma_separated()
        {
            Assert.Equal(new[] { "a", "b" }, CategoryPills.Toggled(new[] { "a" }, "b").ToArray());
            Assert.Equal(new[] { "b" }, CategoryPills.Toggled(new[] { "a", "b" }, "a").ToArray());
            Assert.Equal("a,b", CategoryPills.Join(new[] { "a", "b" }));
            Assert.Null(CategoryPills.Join(new string[0]));
            var pills = new[] { new CategoryRef { Id = "x", Name = "X" }, new CategoryRef { Id = "y", Name = "Y" } };
            Assert.Equal(new[] { "y", "x" }, CategoryPills.Ordered(pills, new[] { "y" }).Select(p => p.Id).ToArray());
        }
    }
}
