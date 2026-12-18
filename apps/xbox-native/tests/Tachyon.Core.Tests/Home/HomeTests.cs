using System;
using System.Linq;
using System.Net;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests.Home
{
    public class HomeLayoutTests
    {
        static TitleCard Card(string id) => new TitleCard { Id = id, Title = id };
        static Row MakeRow(string id, string style = "poster", int n = 5) =>
            new Row { Id = id, Title = id, Style = style, Items = Enumerable.Range(0, n).Select(i => Card(id + i)).ToList() };
        static Chart MakeChart() => new Chart { Id = "c", Name = "Top 10", Items = { new ChartItem { Rank = 1 } } };

        [Fact]
        public void The_chart_goes_under_the_billboard_unless_continue_watching_comes_first()
        {
            var plain = new HomeData { Rows = { MakeRow("a"), MakeRow("b") }, Charts = { MakeChart() } };
            Assert.Equal(new[] { HomeBlockKind.Chart, HomeBlockKind.Row, HomeBlockKind.Row }, HomeLayout.Plan(plain).Select(b => b.Kind));

            var cont = new HomeData { Rows = { MakeRow("continue", "landscape"), MakeRow("b") }, Charts = { MakeChart() } };
            Assert.Equal(new[] { HomeBlockKind.Row, HomeBlockKind.Chart, HomeBlockKind.Row }, HomeLayout.Plan(cont).Select(b => b.Kind));
        }

        [Fact]
        public void Only_the_first_chart_with_entries_shows_and_empty_rows_are_left_out()
        {
            var d = new HomeData
            {
                Rows = { MakeRow("a", n: 0), MakeRow("b") },
                Charts = { new Chart { Id = "empty" }, MakeChart(), new Chart { Id = "c2", Items = { new ChartItem { Rank = 1 } } } },
            };
            var plan = HomeLayout.Plan(d);
            Assert.Equal(2, plan.Count);
            Assert.Equal("c", plan[0].Chart.Id);
            Assert.Equal("b", plan[1].Row.Id);
        }

        [Fact]
        public void Moods_and_the_band_follow_the_row_they_name_or_come_last()
        {
            var d = new HomeData
            {
                Rows = { MakeRow("a"), MakeRow("category:x"), MakeRow("z") },
                Moods = new Moods { After = "category:x", Title = "Mood", Tiles = { new MoodTile { Category = "cozy" } } },
                Band = new Band { After = "category:x", Items = { Card("b1") } },
            };
            Assert.Equal(new[] { HomeBlockKind.Row, HomeBlockKind.Row, HomeBlockKind.Moods, HomeBlockKind.Band, HomeBlockKind.Row },
                HomeLayout.Plan(d).Select(b => b.Kind));

            d.Moods.After = "gone"; d.Band.After = "gone";
            Assert.Equal(new[] { HomeBlockKind.Row, HomeBlockKind.Row, HomeBlockKind.Row, HomeBlockKind.Moods, HomeBlockKind.Band },
                HomeLayout.Plan(d).Select(b => b.Kind));
        }

        [Fact]
        public void A_band_or_moods_with_nothing_in_them_is_left_out()
        {
            var d = new HomeData { Rows = { MakeRow("a") }, Moods = new Moods(), Band = new Band() };
            Assert.Single(HomeLayout.Plan(d));
        }

        [Fact]
        public void Category_rows_are_wide_stills_and_poster_rows_take_requests_after_the_third_card()
        {
            var d = new HomeData { Rows = { MakeRow("category:heist"), MakeRow("p"), MakeRow("short", n: 2), MakeRow("wide", "landscape") } };
            var plan = HomeLayout.Plan(d);
            Assert.True(plan[0].Landscape); Assert.Equal(-1, plan[0].RequestAt);
            Assert.False(plan[1].Landscape); Assert.Equal(2, plan[1].RequestAt);
            Assert.Equal(1, plan[2].RequestAt);
            Assert.True(plan[3].Landscape);
        }

        [Fact]
        public void A_row_carries_what_home_says_about_it()
        {
            var d = TachyonJson.Deserialize<HomeData>(Fixture.Read("home_future.json"));
            var plan = HomeLayout.Plan(d);
            var mix = plan.First(b => b.Kind == HomeBlockKind.Row);
            Assert.Equal("Picked", mix.About.Subtitle);
            Assert.Equal("84 min", mix.About.Tags["x1"]);
        }

        [Fact]
        public void The_billboard_button_says_what_it_will_do()
        {
            var hero = new Hero { Id = "t1", Kind = "show", Next = new TitleCard { Id = "e1", Code = "E1092", DurationMs = 1440000, PositionMs = 360000 } };
            Assert.Equal("Resume E1092 · 18 min left", HomeLayout.ResumeLine(hero));
            hero.Next.PositionMs = 0;
            Assert.Equal("Play E1092", HomeLayout.ResumeLine(hero));
            hero.Next.Code = null;
            Assert.Equal("Play", HomeLayout.ResumeLine(hero));
            Assert.Equal("Play", HomeLayout.ResumeLine(new Hero { Kind = "movie" }));
            hero.Next.PositionMs = 10; hero.Next.DurationMs = null;
            Assert.Equal("Resume", HomeLayout.ResumeLine(hero));
        }

        [Fact]
        public void Play_goes_to_the_next_episode_or_the_film_and_a_bare_show_opens_its_page()
        {
            Assert.Equal("e1", HomeLayout.PlayTarget(new Hero { Id = "t1", Kind = "show", Next = new TitleCard { Id = "e1" } }));
            Assert.Equal("m1", HomeLayout.PlayTarget(new Hero { Id = "m1", Kind = "movie" }));
            Assert.Null(HomeLayout.PlayTarget(new Hero { Id = "t1", Kind = "show" }));
        }

        [Fact]
        public void Time_left_rounds_up_and_never_says_zero()
        {
            Assert.Equal("1 min left", HomeLayout.TimeLeft(60000, 59000));
            Assert.Equal("2 min left", HomeLayout.TimeLeft(120000, 1));
            Assert.Null(HomeLayout.TimeLeft(0, 0));
            Assert.Null(HomeLayout.TimeLeft(null, 5));
        }

        [Fact]
        public void Chart_posters_not_in_the_library_say_why()
        {
            Assert.Equal("Requested", HomeLayout.ChartBadge(new ChartItem { Requested = "mine" }));
            Assert.Equal("On your list", HomeLayout.ChartBadge(new ChartItem { Wanted = true }));
            Assert.Equal("Not here yet", HomeLayout.ChartBadge(new ChartItem()));
        }

        [Fact]
        public void An_episode_card_shows_its_show_and_where_you_are()
        {
            var e = new TitleCard { Kind = "episode", Title = "The Dundies", ShowTitle = "The Office", Code = "S02 E05", DurationMs = 1320000, PositionMs = 607200, Meta = "x" };
            Assert.Equal("The Office", HomeLayout.CardTitle(e));
            Assert.Equal("S02 E05 · 12 min left", HomeLayout.CardMeta(e));
            e.Code = null; e.DurationMs = null;
            Assert.Equal("x", HomeLayout.CardMeta(e));
            var m = new TitleCard { Title = "Heat", Meta = "1995" };
            Assert.Equal("Heat", HomeLayout.CardTitle(m));
            Assert.Equal("1995", HomeLayout.CardMeta(m));
        }

        [Fact]
        public void A_card_that_plays_when_chosen_has_an_info_button_to_its_show()
        {
            var e = new TitleCard { Id = "e1", Kind = "episode", ShowId = "s1", Playable = true };
            Assert.Equal("s1", HomeLayout.InfoTarget(e));
            e.ShowId = null;
            Assert.Equal("e1", HomeLayout.InfoTarget(e));
            Assert.Null(HomeLayout.InfoTarget(new TitleCard { Id = "m1", Kind = "movie", Playable = true }));
            Assert.Null(HomeLayout.InfoTarget(new TitleCard { Id = "e2", Kind = "episode", ShowId = "s1", Playable = false }));
        }

        [Fact]
        public void The_meta_line_joins_the_label_and_meta()
        {
            Assert.Equal("New episode · 1093 eps", HomeLayout.MetaLine(new Hero { Label = "New episode", Meta = "1093 eps" }));
            Assert.Equal("", HomeLayout.MetaLine(new Hero()));
        }
    }

    public class HomeApiTests
    {
        [Fact]
        public async Task Home_loads_from_the_home_route()
        {
            var h = new StubHandler().Json(Fixture.Read("home.json"));
            var home = await Make.Api(h).HomeAsync();
            Assert.Equal("/api/v1/home", h.Requests[0].PathAndQuery);
            Assert.Equal("One Piece", home.Hero.Title);
        }

        [Fact]
        public async Task Libraries_come_from_the_libraries_route()
        {
            var h = new StubHandler().Json("[{\"id\":\"lib1\",\"name\":\"Shows\",\"kind\":\"shows\",\"count\":12,\"countLabel\":\"12 shows\",\"new\":1}]");
            var libs = await Make.Api(h).LibrariesAsync();
            Assert.Equal("/api/v1/libraries", h.Requests[0].PathAndQuery);
            Assert.Equal("shows", libs[0].Kind);
            Assert.Equal("12 shows", libs[0].CountLabel);
        }

        [Fact]
        public async Task Categories_ask_for_a_kind_and_a_category_page_for_its_choices()
        {
            var h = new StubHandler().Json(Fixture.Read("categories.json")).Json(Fixture.Read("category_page.json"));
            var api = Make.Api(h);
            var groups = await api.CategoriesAsync("shows");
            Assert.Equal("/api/v1/categories?kind=shows", h.Requests[0].PathAndQuery);
            Assert.Equal(2, groups.Count);

            var page = await api.CategoryAsync("heist crew", "movies", "90s", "newest", 24, "c1");
            var q = h.Requests[1].PathAndQuery;
            Assert.StartsWith("/api/v1/categories/heist%20crew?", q);
            Assert.Contains("kind=movies", q);
            Assert.Contains("with=90s", q);
            Assert.Contains("sort=newest", q);
            Assert.Contains("limit=24", q);
            Assert.Contains("cursor=c1", q);
            Assert.Equal("Heist", page.Name);
        }

        [Fact]
        public async Task Impressions_and_requests_are_posted()
        {
            var h = new StubHandler().Empty().Empty();
            var api = Make.Api(h);
            await api.ReportImpressionsAsync("{\"items\":[]}");
            await api.AskForTitleAsync("tv", 99);
            Assert.Equal("/api/v1/events/impressions", h.Requests[0].PathAndQuery);
            Assert.Equal("{\"items\":[]}", h.Requests[0].Body);
            Assert.Equal("/api/v1/requests", h.Requests[1].PathAndQuery);
            var body = JObject.Parse(h.Requests[1].Body);
            Assert.Equal("tv", (string)body["mediaType"]);
            Assert.Equal(99L, (long)body["tmdbId"]);
        }
    }

    public class HomeVmTests
    {
        [Fact]
        public async Task Home_loads_then_finds_the_shows_and_movies_libraries()
        {
            var h = new StubHandler().Json(Fixture.Read("home.json"))
                .Json("[{\"id\":\"l1\",\"name\":\"Films\",\"kind\":\"movies\"},{\"id\":\"l2\",\"name\":\"TV\",\"kind\":\"shows\"},{\"id\":\"l3\",\"kind\":\"music\"}]");
            var vm = new HomeVm(Make.Api(h));
            Assert.Equal(HomeLoad.Loading, vm.State);
            await vm.RefreshAsync();
            Assert.Equal(HomeLoad.Ready, vm.State);
            Assert.Equal("l2", vm.ShowsLibrary.Id);
            Assert.Equal("l1", vm.MoviesLibrary.Id);
        }

        [Fact]
        public async Task A_failed_first_load_says_what_happened_and_a_failed_refresh_keeps_the_page()
        {
            var h = new StubHandler().Throw(new System.Net.Http.HttpRequestException("x")).Json(Fixture.Read("home.json")).Json("[]")
                .Throw(new System.Net.Http.HttpRequestException("x"));
            var vm = new HomeVm(Make.Api(h));
            await vm.RefreshAsync();
            Assert.Equal(HomeLoad.Failed, vm.State);
            Assert.False(string.IsNullOrWhiteSpace(vm.Error));
            await vm.RefreshAsync();
            Assert.Equal(HomeLoad.Ready, vm.State);
            await vm.RefreshAsync();
            Assert.Equal(HomeLoad.Ready, vm.State);
            Assert.NotNull(vm.Data);
        }

        [Fact]
        public async Task Libraries_failing_leaves_home_alone()
        {
            var h = new StubHandler().Json(Fixture.Read("home.json")).Throw(new System.Net.Http.HttpRequestException("x"));
            var vm = new HomeVm(Make.Api(h));
            await vm.RefreshAsync();
            Assert.Equal(HomeLoad.Ready, vm.State);
            Assert.Null(vm.ShowsLibrary);
        }
    }

    public class CategoryTests
    {
        [Fact]
        public void Counts_are_short()
        {
            Assert.Equal("42", CategoryText.ShortCount(42));
            Assert.Equal("1.2K", CategoryText.ShortCount(1234));
            Assert.Equal("1.0K", CategoryText.ShortCount(1000));
            Assert.Equal("16K", CategoryText.ShortCount(15600));
        }

        [Fact]
        public void The_line_under_a_card_says_series_or_film_and_the_year()
        {
            Assert.Equal("Film · 1995", CategoryText.KindYear(new TitleCard { Kind = "movie", Year = 1995 }));
            Assert.Equal("Series", CategoryText.KindYear(new TitleCard { Kind = "show" }));
            Assert.Equal("", CategoryText.KindYear(new TitleCard { Kind = "season" }));
        }

        [Fact]
        public void The_page_line_counts_titles_and_what_can_be_asked_for()
        {
            var p = TachyonJson.Deserialize<CategoryPage>(Fixture.Read("category_page.json"));
            Assert.Equal("Plans, crews, and one last job. 42 in your library, 18 more you can ask for.", CategoryText.PageLine(p));
            p.ToRequest.Clear(); p.LibraryCount = 1; p.Description = "";
            Assert.Equal("1 in your library.", CategoryText.PageLine(p));
            p.LibraryCount = 6311; p.RequestCount = 7122; p.ToRequest.Add(new RequestSuggestion { Title = "Big" });
            Assert.Equal("6,311 in your library, 7,122 more you can ask for.", CategoryText.PageLine(p));
        }

        [Fact]
        public void The_sheet_filters_by_name_and_drops_empty_groups()
        {
            var groups = TachyonJson.Deserialize<CategoryGroups>(Fixture.Read("categories.json")).Groups;
            var f = CategorySheetVm.Filter(groups, "  HEI ");
            Assert.Single(f);
            Assert.Equal("Heist", f[0].Items[0].Name);
            Assert.Equal(2, CategorySheetVm.Filter(groups, "").Count);
            Assert.Empty(CategorySheetVm.Filter(groups, "zzz"));
            Assert.False(CategorySheetVm.ShowsCount(groups[0]));
            Assert.True(CategorySheetVm.ShowsCount(groups[1]));
        }

        [Fact]
        public async Task The_sheet_reloads_for_a_kind()
        {
            var h = new StubHandler().Json(Fixture.Read("categories.json")).Json("{\"groups\":[]}");
            var vm = new CategorySheetVm(Make.Api(h));
            await vm.LoadAsync();
            Assert.Equal(HomeLoad.Ready, vm.State);
            Assert.Equal(2, vm.Groups.Count);
            await vm.LoadAsync("movies");
            Assert.Equal("/api/v1/categories?kind=movies", h.Requests[1].PathAndQuery);
            Assert.Empty(vm.Groups);
        }

        [Fact]
        public async Task A_category_page_narrows_sorts_and_shows_more()
        {
            var h = new StubHandler()
                .Json(Fixture.Read("category_page.json"))
                .Json("{\"id\":\"heist\",\"items\":[{\"id\":\"m9\",\"title\":\"More\"}],\"nextCursor\":null}")
                .Json(Fixture.Read("category_page.json"))
                .Json(Fixture.Read("category_page.json"));
            var vm = new CategoryVm(Make.Api(h), "heist");
            await vm.RefreshAsync();
            Assert.Equal(2, vm.Items.Count);
            Assert.Equal("c2", vm.Cursor);
            Assert.Equal("Show all 42", vm.MoreLabel);

            await vm.LoadMoreAsync();
            Assert.Equal(3, vm.Items.Count);
            Assert.Null(vm.Cursor);
            Assert.Contains("cursor=c2", h.Requests[1].PathAndQuery);
            Assert.Contains("limit=200", h.Requests[1].PathAndQuery);

            await vm.PickChipAsync("90s");
            Assert.Equal(2, vm.Items.Count);
            Assert.Contains("with=90s", h.Requests[2].PathAndQuery);
            await vm.PickChipAsync("90s");
            Assert.DoesNotContain("with=", h.Requests[3].PathAndQuery);
            Assert.Null(vm.Chip);
        }

        [Fact]
        public async Task Asking_for_a_title_marks_it_asked_and_a_failure_does_not()
        {
            var h = new StubHandler().Json(Fixture.Read("category_page.json")).Empty().Throw(new System.Net.Http.HttpRequestException("x"));
            var vm = new CategoryVm(Make.Api(h), "heist");
            await vm.RefreshAsync();
            var a = vm.Page.ToRequest[0];
            var b = vm.Page.ToRequest[1];
            Assert.False(vm.IsAsked(a));
            Assert.True(vm.IsAsked(b)); // someone already asked
            Assert.True(await vm.RequestAsync(a));
            Assert.True(vm.IsAsked(a));
            var c = new RequestSuggestion { MediaType = "movie", TmdbId = 1 };
            Assert.False(await vm.RequestAsync(c));
            Assert.False(vm.IsAsked(c));
        }

        [Fact]
        public async Task A_failed_page_can_be_tried_again()
        {
            var h = new StubHandler().Throw(new System.Net.Http.HttpRequestException("x")).Json(Fixture.Read("category_page.json"));
            var vm = new CategoryVm(Make.Api(h), "heist");
            await vm.RefreshAsync();
            Assert.Equal(HomeLoad.Failed, vm.State);
            await vm.RefreshAsync();
            Assert.Equal(HomeLoad.Ready, vm.State);
        }
    }

    public class ImpressionTests
    {
        [Fact]
        public void Glances_are_dropped_and_looks_are_kept()
        {
            var log = new ImpressionLog();
            log.Record("t1", "continue", 0, visibleMs: 500);
            Assert.Null(log.Take());
            log.Record("t1", "continue", 3, visibleMs: 1500);
            log.Record("t2", "continue", 1, focusMs: 10);
            log.Record("t3", "row", 0, opened: true);
            Assert.Equal(3, log.Count);
        }

        [Fact]
        public void The_batch_adds_up_per_row_and_title_with_the_best_slot_and_a_cap()
        {
            var log = new ImpressionLog();
            log.Record("t1", "a", 5, 40000, 1000);
            log.Record("t1", "a", 2, 40000, 1000, opened: true);
            var body = JObject.Parse(log.Take());
            var item = (JObject)body["items"][0];
            Assert.Equal("t1", (string)item["titleId"]);
            Assert.Equal("a", (string)item["surface"]);
            Assert.Equal(2, (int)item["slot"]);
            Assert.Equal(60000, (long)item["visibleMs"]);
            Assert.Equal(2000, (long)item["focusMs"]);
            Assert.True((bool)item["opened"]);
            Assert.Null(log.Take());
        }

        [Fact]
        public void A_batch_holds_at_most_300_and_the_rest_waits()
        {
            var log = new ImpressionLog();
            for (var i = 0; i < 305; i++) log.Record("t" + i, "a", i, 2000);
            Assert.Equal(300, ((JArray)JObject.Parse(log.Take())["items"]).Count);
            Assert.Equal(5, log.Count);
            var rest = (JArray)JObject.Parse(log.Take())["items"];
            Assert.Equal("t300", (string)rest[0]["titleId"]);
        }

        [Fact]
        public void An_episode_counts_as_its_show()
        {
            Assert.Equal("show1", ImpressionLog.ImpressionId(new TitleCard { Id = "e1", Kind = "episode", ShowId = "show1" }));
            Assert.Equal("e1", ImpressionLog.ImpressionId(new TitleCard { Id = "e1", Kind = "episode" }));
            Assert.Equal("m1", ImpressionLog.ImpressionId(new TitleCard { Id = "m1" }));
            var log = new ImpressionLog();
            log.RecordOpened(new TitleCard { Id = "e1", Kind = "episode", ShowId = "show1" }, "continue", 4);
            log.RecordOpened(new TitleCard { Id = "x" }, null, 0);
            Assert.Equal(1, log.Count);
        }

        [Fact]
        public void The_timer_counts_the_time_on_screen_and_in_focus()
        {
            long now = 1000;
            var t = new ImpressionTimer(() => now);
            t.SetVisible(true);
            now += 3000;
            t.SetFocused(true);
            now += 2000;
            t.SetFocused(false);
            now += 500;
            t.SetVisible(false);
            now += 9000;
            t.SetVisible(true);
            now += 1000;
            t.Finish(out var visible, out var focus);
            Assert.Equal(6500, visible);
            Assert.Equal(2000, focus);
            t.Finish(out visible, out focus);
            Assert.Equal(0, visible);
        }

        [Fact]
        public void A_card_counts_as_seen_when_half_of_it_is_inside_the_viewport()
        {
            Assert.True(ImpressionTimer.IsHalfVisible(200, 300, 200, 150));
            Assert.False(ImpressionTimer.IsHalfVisible(200, 300, 200, 149));
            Assert.False(ImpressionTimer.IsHalfVisible(0, 0, 0, 0));
        }
    }
}
