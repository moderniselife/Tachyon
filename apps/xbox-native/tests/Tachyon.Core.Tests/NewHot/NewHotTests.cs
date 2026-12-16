using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class NewHotTests
    {
        const string Charts = @"{""region"":""IE"",""regions"":[{""code"":""IE"",""name"":""Ireland""},{""code"":""GB"",""name"":""United Kingdom""}],
          ""charts"":[
            {""id"":""netflix-shows"",""name"":""Top 10 shows on Netflix in Ireland"",""service"":""netflix"",""items"":[{""rank"":1,""mediaType"":""tv"",""tmdbId"":5,""title"":""Alpha"",""titleId"":""t1""}],
             ""related"":[{""rank"":1,""mediaType"":""movie"",""tmdbId"":9,""title"":""Like Alpha"",""titleId"":""t9""}]},
            {""id"":""netflix-films"",""name"":""Top 10 films on Netflix in Ireland"",""service"":""netflix"",""items"":[{""rank"":1,""mediaType"":""movie"",""tmdbId"":6,""title"":""Beta""}]},
            {""id"":""disney-shows"",""name"":""Popular shows on Disney+ in Ireland"",""service"":""disney"",""items"":[{""rank"":1,""mediaType"":""tv"",""tmdbId"":7,""title"":""Gamma"",""requested"":""others"",""wanted"":true}]},
            {""id"":""empty"",""name"":""Nothing"",""items"":[]}]}";

        const string ForYou = @"{""region"":""IE"",""regionName"":""Ireland"",""chip"":""all"",
          ""chips"":[{""id"":""all"",""name"":""All""},{""id"":""drama"",""name"":""Drama""}],
          ""coming"":[{""date"":""2026-12-18"",""title"":""Series 2"",""reason"":""You watch it"",""tags"":""Drama"",""titleId"":""t1"",""action"":""remind""},
                      {""date"":""2026-12-19"",""title"":""A Film"",""mediaType"":""movie"",""tmdbId"":44,""action"":""request""}],
          ""comingTitle"":""Coming this week"",
          ""top"":{""title"":""Top 10 in Ireland"",""subtitle"":""Today"",""items"":[
             {""rank"":1,""item"":{""rank"":1,""mediaType"":""tv"",""tmdbId"":5,""title"":""Alpha""},""status"":""library"",""detail"":""Netflix""},
             {""rank"":2,""item"":{""rank"":2,""mediaType"":""tv"",""tmdbId"":6,""title"":""B""},""status"":""requested""},
             {""rank"":3,""item"":{""rank"":3,""mediaType"":""tv"",""tmdbId"":7,""title"":""C""}},
             {""rank"":4,""item"":{""rank"":4,""mediaType"":""tv"",""tmdbId"":8,""title"":""D""}},
             {""rank"":5,""item"":{""rank"":5,""mediaType"":""tv"",""tmdbId"":9,""title"":""E""}}]},
          ""watching"":[{""card"":{""id"":""w1"",""title"":""Watched""},""people"":3}],
          ""arrived"":[{""card"":{""id"":""a1"",""title"":""New""},""tag"":""New episode""}]}";

        static PathStub Server() => new PathStub()
            .On("GET", "/charts", Charts)
            .On("GET", "/new-hot", ForYou)
            .On("GET", "/requests", @"{""items"":[{""id"":""r1"",""title"":""Wanted"",""mediaType"":""tv"",""tmdbId"":3,""status"":""available"",""titleId"":""t3""}]}");

        [Fact]
        public void Charts_and_new_hot_decode()
        {
            var charts = TachyonJson.Deserialize<ChartsResponse>(Charts);
            Assert.Equal("IE", charts.Region);
            Assert.Equal(2, charts.Regions.Count);
            Assert.Equal("t9", charts.Charts[0].Related[0].TitleId);
            var d = TachyonJson.Deserialize<NewHotData>(ForYou);
            Assert.Equal("Coming this week", d.ComingTitle);
            Assert.Equal(2, d.Coming.Count);
            Assert.Equal("movie", d.Coming[1].MediaType);
            Assert.Equal(44L, d.Coming[1].TmdbId);
            Assert.Equal("library", d.Top.Items[0].Status);
            Assert.Equal("none", d.Top.Items[2].Status);
            Assert.Equal(3, d.Watching[0].People);
            Assert.Equal("New episode", d.Arrived[0].Tag);
        }

        [Fact]
        public void A_service_chip_is_the_name_without_the_words_around_it()
        {
            var filled = NewHotLogic.Filled(TachyonJson.Deserialize<ChartsResponse>(Charts));
            Assert.Equal(3, filled.Count); // the empty chart is left out
            var services = NewHotLogic.Services(filled);
            Assert.Equal(new[] { "netflix", "disney" }, services.Select(s => s.Key).ToArray());
            Assert.Equal(new[] { "Netflix", "Disney+" }, services.Select(s => s.Value).ToArray());
        }

        [Fact]
        public void A_service_shows_its_films_or_shows_chart_and_falls_back_to_the_first()
        {
            var filled = NewHotLogic.Filled(TachyonJson.Deserialize<ChartsResponse>(Charts));
            var netflix = NewHotLogic.OfService(filled, "netflix");
            Assert.Equal("netflix-shows", NewHotLogic.Pick(netflix, false).Id);
            Assert.Equal("netflix-films", NewHotLogic.Pick(netflix, true).Id);
            var disney = NewHotLogic.OfService(filled, "disney");
            Assert.Equal("disney-shows", NewHotLogic.Pick(disney, true).Id);
            Assert.Null(NewHotLogic.Pick(new List<Chart>(), false));
        }

        [Fact]
        public void A_chart_without_a_service_keeps_its_own_name()
        {
            Assert.Equal("Popular this week", NewHotLogic.ServiceName(new Chart { Id = "x", Name = "Popular this week" }));
            Assert.Equal("x", NewHotLogic.ServiceKey(new Chart { Id = "x" }));
        }

        [Fact]
        public void Dates_split_into_the_weekday_and_the_day()
        {
            var parts = NewHotLogic.DayParts("2026-12-17", CultureInfo.InvariantCulture);
            Assert.Equal(new[] { "THU", "17" }, parts);
            Assert.Equal(new[] { "", "" }, NewHotLogic.DayParts("soon", CultureInfo.InvariantCulture));
        }

        [Fact]
        public void Coming_entries_say_what_can_be_done_and_what_was()
        {
            var remind = new NewHotComing { Action = "remind" };
            Assert.Equal("Remind me", NewHotLogic.ComingButtonLabel(remind, false));
            Assert.Null(NewHotLogic.ComingButtonLabel(remind, true));
            Assert.Equal("On My List", NewHotLogic.ComingDoneLabel(remind, true));
            var ask = new NewHotComing { Action = "request" };
            Assert.Equal("Request", NewHotLogic.ComingButtonLabel(ask, false));
            Assert.Equal("Requested", NewHotLogic.ComingDoneLabel(ask, true));
            Assert.Equal("On My List", NewHotLogic.ComingDoneLabel(new NewHotComing { Action = "listed" }, false));
            Assert.Equal("Requested", NewHotLogic.ComingDoneLabel(new NewHotComing { Action = "requested" }, false));
            Assert.Null(NewHotLogic.ComingButtonLabel(new NewHotComing { Action = "none" }, false));
        }

        [Fact]
        public void The_top_ten_shows_four_then_all()
        {
            var top = TachyonJson.Deserialize<NewHotData>(ForYou).Top;
            Assert.Equal(4, NewHotLogic.Shown(top, false).Count);
            Assert.Equal(5, NewHotLogic.Shown(top, true).Count);
            Assert.Empty(NewHotLogic.Shown(null, true));
            Assert.Equal("In your library", NewHotLogic.TopStatusLabel("library"));
            Assert.Equal("Not here", NewHotLogic.TopStatusLabel("none"));
        }

        [Fact]
        public async Task It_loads_charts_for_you_and_requests_side_by_side()
        {
            var h = Server();
            var vm = new NewHotVm(h.Api());
            await vm.StartAsync();
            Assert.Equal("IE", vm.Charts.Region);
            Assert.Equal("Coming this week", vm.ForYou.ComingTitle);
            Assert.True(vm.RequestsOn);
            Assert.Equal(4, vm.Tabs.Count);
            Assert.False(vm.ChartsLoading);
            Assert.False(vm.ForYouLoading);
            Assert.Equal("?chip=all&days=7", h.To("GET", "/new-hot").Single().Uri.Query);
        }

        [Fact]
        public async Task The_requested_tab_is_left_out_when_the_server_has_no_requests()
        {
            var h = new PathStub().On("GET", "/charts", Charts).On("GET", "/new-hot", ForYou);
            var vm = new NewHotVm(h.Api());
            await vm.StartAsync();
            Assert.False(vm.RequestsOn);
            Assert.Equal(3, vm.Tabs.Count);
            Assert.NotNull(vm.ForYou); // the rest still shows
        }

        [Fact]
        public async Task Coming_soon_looks_sixty_days_ahead_and_for_you_goes_back_to_seven()
        {
            var h = Server();
            var vm = new NewHotVm(h.Api());
            await vm.StartAsync();
            await vm.ShowAsync(NewHotTab.ComingSoon);
            Assert.Equal(60, vm.Days);
            Assert.Equal("?chip=all&days=60", h.To("GET", "/new-hot").Last().Uri.Query);
            await vm.ShowAsync(NewHotTab.Top10); // the Top 10 doesn't reload For you
            Assert.Equal(2, h.To("GET", "/new-hot").Count());
            await vm.ShowAsync(NewHotTab.ForYou);
            Assert.Equal("?chip=all&days=7", h.To("GET", "/new-hot").Last().Uri.Query);
        }

        [Fact]
        public async Task A_chip_reloads_for_you_with_the_chip_and_the_country()
        {
            var h = Server();
            var vm = new NewHotVm(h.Api());
            await vm.StartAsync();
            await vm.PickRegionAsync("GB");
            Assert.Equal("?region=GB", h.To("GET", "/charts").Last().Uri.Query);
            await vm.PickChipAsync("drama");
            Assert.Equal("?chip=drama&region=GB&days=7", h.To("GET", "/new-hot").Last().Uri.Query);
            var asked = h.Requests.Count;
            await vm.PickChipAsync("drama"); // already chosen
            Assert.Equal(asked, h.Requests.Count);
        }

        [Fact]
        public async Task A_failed_page_says_so_in_plain_words_and_can_be_tried_again()
        {
            var h = new PathStub().On("GET", "/charts", Charts);
            var vm = new NewHotVm(h.Api());
            await vm.StartAsync();
            Assert.NotNull(vm.ForYouError);
            Assert.Null(vm.ChartsError);
            Assert.Null(vm.ForYou);
            Assert.False(vm.ForYouLoading);
        }

        [Fact]
        public async Task Remind_me_puts_it_on_my_list_and_request_asks_for_it()
        {
            var h = Server().On("PUT", "/titles/t1/watchlist", "{}").On("POST", "/requests", @"{""id"":""r9"",""title"":""A Film"",""status"":""pending""}");
            var vm = new NewHotVm(h.Api());
            await vm.StartAsync();
            Assert.True(await vm.ActAsync(vm.ForYou.Coming[0]));
            Assert.Single(h.To("PUT", "/titles/t1/watchlist"));
            Assert.True(await vm.ActAsync(vm.ForYou.Coming[1]));
            var post = h.To("POST", "/requests").Single();
            Assert.Contains("\"mediaType\":\"movie\"", post.Body);
            Assert.Contains("\"tmdbId\":44", post.Body);
            Assert.False(await vm.ActAsync(new NewHotComing { Action = "none" }));
        }

        [Fact]
        public async Task A_failed_action_answers_false()
        {
            var h = Server(); // no route for the watchlist: the server says 404
            var vm = new NewHotVm(h.Api());
            await vm.StartAsync();
            Assert.False(await vm.ActAsync(vm.ForYou.Coming[0]));
        }
    }
}
