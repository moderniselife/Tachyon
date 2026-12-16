using System;
using System.Linq;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class RequestsTests
    {
        const string Hits = @"{""items"":[
          {""mediaType"":""movie"",""tmdbId"":603,""title"":""The Matrix"",""year"":1999,""status"":""none""},
          {""mediaType"":""tv"",""tmdbId"":1399,""title"":""Thrones"",""status"":""pending""},
          {""mediaType"":""movie"",""tmdbId"":10,""title"":""Here"",""status"":""available"",""titleId"":""t10""}]}";

        const string Mine = @"{""items"":[{""id"":""r1"",""title"":""Dune"",""mediaType"":""movie"",""tmdbId"":5,""year"":2021,""status"":""pending""}]}";

        static PathStub Server(bool canRequest = true) => new PathStub()
            .On("GET", "/requests/status", @"{""enabled"":true,""canRequest"":" + (canRequest ? "true" : "false") + @",""music"":true}")
            .On("GET", "/requests", Mine)
            .On("GET", "/requests/search", Hits);

        static RequestsVm Vm(PathStub h, string q = null) => new RequestsVm(h.Api(), q) { Debounce = TimeSpan.Zero };

        [Theory]
        [InlineData("none", "Not requested")]
        [InlineData("pending", "Waiting for approval")]
        [InlineData("processing", "Downloading")]
        [InlineData("sent", "Downloading")]
        [InlineData("partial", "Partly available")]
        [InlineData("available", "Available")]
        [InlineData("declined", "Declined")]
        [InlineData("failed", "Not found yet")]
        [InlineData("odd", "Odd")]
        public void Statuses_read_as_plain_words(string status, string label) => Assert.Equal(label, RequestLogic.StatusLabel(status));

        [Fact]
        public void A_request_has_a_tone_and_words()
        {
            Assert.Equal("ready", RequestLogic.State("available").Tone);
            Assert.Equal("Ready to watch", RequestLogic.State("available").Label);
            Assert.Equal("wait", RequestLogic.State("pending").Tone);
            Assert.Equal("muted", RequestLogic.State("declined").Tone);
            Assert.Equal("accent", RequestLogic.State("searching").Tone);
            Assert.Equal("Approved", RequestLogic.State("approved").Label);
        }

        [Fact]
        public void Meta_and_labels()
        {
            Assert.Equal("2019 · Series", RequestLogic.Meta(2019, "tv"));
            Assert.Equal("Film", RequestLogic.Meta(null, "movie"));
            Assert.Equal("Request all seasons", RequestLogic.RequestLabel(new OutsideHit { MediaType = "tv" }));
            Assert.Equal("Request", RequestLogic.RequestLabel(new OutsideHit { MediaType = "movie" }));
            Assert.True(RequestLogic.CanRequest(new OutsideHit(), true));
            Assert.False(RequestLogic.CanRequest(new OutsideHit(), false));
            Assert.False(RequestLogic.CanRequest(new OutsideHit { Status = "pending" }, true));
            Assert.False(RequestLogic.CanRequest(new OutsideHit { TitleId = "t" }, true));
            Assert.False(RequestLogic.Visible(null));
            Assert.False(RequestLogic.Visible(new TitleRequestsStatus { Enabled = false }));
        }

        [Fact]
        public async Task The_list_decodes_and_loads_with_the_status()
        {
            var h = Server();
            var vm = Vm(h);
            await vm.StartAsync();
            Assert.True(vm.Status.Enabled);
            Assert.True(vm.CanRequest);
            Assert.False(vm.Off);
            Assert.Equal("Dune", vm.Mine.Single().Title);
            Assert.Equal(2021, vm.Mine.Single().Year);
        }

        [Fact]
        public async Task Requests_that_are_off_are_reported_so_the_screen_can_say_so()
        {
            var h = new PathStub().On("GET", "/requests/status", @"{""enabled"":false}").On("GET", "/requests", @"{""items"":[]}");
            var vm = Vm(h);
            await vm.StartAsync();
            Assert.True(vm.Off);
        }

        [Fact]
        public async Task Text_from_Search_is_looked_up_straight_away()
        {
            var h = Server();
            var vm = Vm(h, "matrix");
            await vm.StartAsync();
            Assert.Equal("?q=matrix", h.To("GET", "/requests/search").Single().Uri.Query);
            Assert.Equal(RequestSearchState.Done, vm.State);
            Assert.Equal(3, vm.Results.Count);
        }

        [Fact]
        public async Task Under_two_letters_clears_the_results_and_asks_nothing()
        {
            var h = Server();
            var vm = Vm(h);
            await vm.StartAsync();
            await vm.OnQueryAsync("m");
            Assert.Null(vm.Results);
            Assert.Equal(RequestSearchState.Idle, vm.State);
            Assert.Empty(h.To("GET", "/requests/search"));
        }

        [Fact]
        public async Task Typing_on_drops_the_older_search()
        {
            var h = Server();
            var vm = new RequestsVm(h.Api()) { Debounce = TimeSpan.FromMilliseconds(80) };
            await vm.StartAsync();
            var first = vm.OnQueryAsync("ma");
            var second = vm.OnQueryAsync("mat");
            await Task.WhenAll(first, second);
            Assert.Equal("?q=mat", h.To("GET", "/requests/search").Single().Uri.Query);
        }

        [Fact]
        public async Task A_failed_search_says_what_happened()
        {
            var h = new PathStub().On("GET", "/requests/status", @"{""enabled"":true,""canRequest"":true}").On("GET", "/requests", Mine);
            var vm = Vm(h);
            await vm.StartAsync();
            await vm.OnQueryAsync("matrix", true);
            Assert.Equal(RequestSearchState.Failed, vm.State);
            Assert.False(string.IsNullOrWhiteSpace(vm.SearchError));
        }

        [Fact]
        public async Task Asking_sends_the_type_and_id_then_reloads_the_list()
        {
            var h = Server().On("POST", "/requests", @"{""id"":""r2"",""title"":""The Matrix"",""status"":""pending""}");
            var vm = Vm(h);
            await vm.StartAsync();
            await vm.OnQueryAsync("matrix", true);
            var matrix = vm.Results[0];
            Assert.Equal("Request", vm.ButtonLabel(matrix));
            await vm.RequestAsync(matrix);
            var post = h.To("POST", "/requests").Single();
            Assert.Contains("\"mediaType\":\"movie\"", post.Body);
            Assert.Contains("\"tmdbId\":603", post.Body);
            Assert.Null(vm.Pending);
            Assert.Null(vm.Error);
            Assert.Equal(2, h.To("GET", "/requests").Count());
            Assert.Null(vm.ButtonLabel(matrix));
            Assert.Equal("Requested", vm.DoneLabel(matrix));
        }

        [Fact]
        public async Task Hits_that_are_here_or_already_asked_for_have_no_button()
        {
            var vm = Vm(Server());
            await vm.StartAsync();
            await vm.OnQueryAsync("matrix", true);
            Assert.Equal("Request all seasons", vm.ButtonLabel(new OutsideHit { MediaType = "tv", TmdbId = 1 }));
            Assert.Null(vm.ButtonLabel(vm.Results[1]));
            Assert.Equal("Waiting for approval", vm.DoneLabel(vm.Results[1]));
            Assert.Null(vm.ButtonLabel(vm.Results[2]));
            Assert.Null(vm.DoneLabel(vm.Results[2])); // it is here: "Watch now"
        }

        [Fact]
        public async Task A_profile_that_cant_request_gets_no_button()
        {
            var vm = Vm(Server(false));
            await vm.StartAsync();
            await vm.OnQueryAsync("matrix", true);
            Assert.False(vm.CanRequest);
            Assert.Null(vm.ButtonLabel(vm.Results[0]));
        }

        [Fact]
        public async Task A_refused_request_keeps_the_page_and_says_why()
        {
            var h = Server().On("POST", "/requests", @"{""error"":""Already requested.""}", System.Net.HttpStatusCode.Conflict);
            var vm = Vm(h);
            await vm.StartAsync();
            await vm.OnQueryAsync("matrix", true);
            await vm.RequestAsync(vm.Results[0]);
            Assert.False(string.IsNullOrWhiteSpace(vm.Error));
            Assert.Null(vm.Pending);
            Assert.Empty(vm.Requested);
        }

        [Fact]
        public async Task Removing_a_request_deletes_it_and_reloads()
        {
            var h = Server().On("DELETE", "/requests/r1", null, System.Net.HttpStatusCode.NoContent);
            var vm = Vm(h);
            await vm.StartAsync();
            await vm.CancelAsync(vm.Mine.Single());
            Assert.Single(h.To("DELETE", "/requests/r1"));
            Assert.Equal(2, h.To("GET", "/requests").Count());
        }
    }
}
