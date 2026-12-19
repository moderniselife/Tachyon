using System;
using System.Collections.Generic;
using System.Linq;
using System.Net;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests.Title
{
    /// <summary>A fake server that answers by "METHOD /path" (the view models ask for several things at once, so a queue would not do).</summary>
    sealed class RoutedServer : HttpMessageHandler
    {
        public readonly Dictionary<string, Func<string, (HttpStatusCode, string)>> Routes = new Dictionary<string, Func<string, (HttpStatusCode, string)>>();
        public readonly List<string> Calls = new List<string>();
        public readonly List<string> Bodies = new List<string>();

        public RoutedServer On(string route, string json) { Routes[route] = b => (HttpStatusCode.OK, json); return this; }
        public RoutedServer Fail(string route, HttpStatusCode code = HttpStatusCode.InternalServerError) { Routes[route] = b => (code, "{\"error\":{\"code\":\"x\",\"message\":\"Nope.\"}}"); return this; }

        protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken ct)
        {
            var route = request.Method + " " + request.RequestUri.AbsolutePath.Replace("/api/v1", "");
            var body = request.Content == null ? "" : await request.Content.ReadAsStringAsync();
            lock (Calls) { Calls.Add(route); Bodies.Add(body); }
            if (!Routes.TryGetValue(route, out var answer)) return new HttpResponseMessage(HttpStatusCode.NotFound) { Content = new StringContent("{\"error\":{\"code\":\"nf\",\"message\":\"No such route in the test: " + route + "\"}}") };
            var (code, json) = answer(body);
            return new HttpResponseMessage(code) { Content = new StringContent(json ?? "", System.Text.Encoding.UTF8, "application/json") };
        }

        public ApiClient Api() => new ApiClient(() => new Conn("http://srv:8790", "tok", "p1"), this);
        public int Count(string route) { lock (Calls) return Calls.Count(c => c == route); }
    }

    public class TitleVmTests
    {
        static string Read(string name) => System.IO.File.ReadAllText(System.IO.Path.Combine(Folder(), name));
        static string Folder([System.Runtime.CompilerServices.CallerFilePath] string here = "") => System.IO.Path.GetDirectoryName(here);

        static RoutedServer Show() => new RoutedServer()
            .On("GET /titles/sh1", Read("show_detail.json"))
            .On("GET /titles/s1/children", Read("children.json"))
            .On("GET /titles/s2/children", "[]")
            .On("GET /marks", "{\"favorites\":[\"e3\"],\"ratings\":{\"e1\":8}}")
            .On("GET /requests/status", "{\"enabled\":true,\"canRequest\":true}")
            .On("GET /titles/sh1/missing", Read("missing.json"));

        [Fact]
        public async Task A_show_opens_on_the_season_of_its_next_episode_with_marks_and_gaps()
        {
            var server = Show().On("GET /titles/s2/children", Read("children.json"));
            var vm = new TitleVm(server.Api(), "sh1");
            await vm.LoadAsync();
            // let the missing-seasons call (started without waiting) finish
            for (var i = 0; i < 50 && vm.Missing == null; i++) await Task.Delay(20);

            Assert.Equal("Severance", vm.Detail.Title);
            Assert.Equal("s2", vm.SelectedSeason.Id);
            Assert.Equal(3, vm.Episodes.Count);
            Assert.False(vm.EpisodesLoading);
            Assert.Contains("e3", vm.Loved);
            Assert.Equal(8, vm.Ratings["e1"]);
            Assert.NotNull(vm.Missing);
            Assert.Equal(new[] { 2, 4, 7 }, vm.GapsFor(1).Select(g => g.Episode).ToArray());
            Assert.Empty(vm.GapsFor(null));
            // season 3 is whole-missing and requested, season 4 is coming
            Assert.Equal(new[] { 3 }, vm.AbsentSeasons().Select(s => s.Number).ToArray());
            Assert.Equal(new[] { 4 }, vm.ComingSeasons().Select(s => s.Number).ToArray());
            Assert.True(vm.IsSeasonRequested(3));
            Assert.True(vm.IsEpisodeRequested(1, 2));
            Assert.False(vm.IsEpisodeRequested(1, 4));
        }

        [Fact]
        public async Task Choosing_a_season_loads_its_episodes_and_only_the_last_choice_counts()
        {
            var server = Show();
            var vm = new TitleVm(server.Api(), "sh1");
            await vm.LoadAsync();
            await vm.SelectSeasonAsync(vm.Detail.Seasons[0]);
            Assert.Equal("s1", vm.SelectedSeason.Id);
            Assert.Equal(3, vm.Episodes.Count);
            await vm.SelectSeasonAsync(vm.Detail.Seasons[1]);
            Assert.Empty(vm.Episodes);
            Assert.False(vm.EpisodesLoading);
        }

        [Fact]
        public async Task A_page_that_cannot_load_says_so_in_plain_words()
        {
            var vm = new TitleVm(new RoutedServer().Fail("GET /titles/x", HttpStatusCode.NotFound).On("GET /marks", "{}").Api(), "x");
            await vm.LoadAsync();
            Assert.Null(vm.Detail);
            Assert.False(vm.DetailLoading);
            Assert.Equal("Nope.", vm.DetailError);
        }

        [Fact]
        public async Task A_movie_has_no_episodes_and_asks_nothing_about_missing_seasons()
        {
            var server = new RoutedServer().On("GET /titles/m1", "{\"id\":\"m1\",\"kind\":\"movie\",\"title\":\"Heat\",\"versions\":[{\"fileId\":\"a\",\"label\":\"1080p\"}]}").On("GET /marks", "{}");
            var vm = new TitleVm(server.Api(), "m1");
            await vm.LoadAsync();
            Assert.Empty(vm.Episodes);
            Assert.Null(vm.SelectedSeason);
            Assert.Equal(0, server.Count("GET /titles/m1/missing"));
            Assert.Single(vm.Detail.Versions);
        }

        [Fact]
        public async Task Hearts_and_stars_change_at_once_and_are_undone_when_the_server_says_no()
        {
            var server = Show().On("PUT /titles/e1/favorite", "{}").Fail("PUT /titles/e1/rating");
            var vm = new TitleVm(server.Api(), "sh1");
            await vm.LoadAsync();
            await vm.ToggleLoveAsync("e1");
            Assert.Contains("e1", vm.Loved);
            await vm.ToggleLoveAsync("e3"); // no route for DELETE favorite: refused, so it comes back
            Assert.Contains("e3", vm.Loved);
            await vm.RateAsync("e1", 2); // refused: the old rating stays
            Assert.Equal(8, vm.Ratings["e1"]);
            await vm.RateAsync("e9", 5);
            Assert.False(vm.Ratings.ContainsKey("e9"));
        }

        [Fact]
        public async Task Marking_watched_refreshes_the_page()
        {
            var server = Show().On("POST /titles/e1/watched", "{}");
            var vm = new TitleVm(server.Api(), "sh1");
            await vm.LoadAsync();
            var before = server.Count("GET /titles/sh1");
            await vm.ToggleWatchedAsync("e1", true);
            Assert.Equal(before + 1, server.Count("GET /titles/sh1"));
            Assert.False(vm.WatchedBusy);
        }

        [Fact]
        public async Task Marking_watched_says_so_at_once_and_unmarking_too()
        {
            var server = Show().On("POST /titles/sh1/watched", "{}").On("DELETE /titles/sh1/watched", "{}");
            var vm = new TitleVm(server.Api(), "sh1") { NoticeMs = 30 };
            await vm.LoadAsync();
            var seen = new List<string>();
            vm.PropertyChanged += (s, a) => { if (a.PropertyName == nameof(TitleVm.Notice) && vm.Notice != null) seen.Add(vm.Notice); };
            await vm.ToggleWatchedAsync("sh1", true);
            Assert.Equal(new[] { "Marked as watched" }, seen);
            await vm.ToggleWatchedAsync("sh1", false);
            Assert.Equal(new[] { "Marked as watched", "Marked as unwatched" }, seen);
            for (var i = 0; i < 50 && vm.Notice != null; i++) await Task.Delay(20);
            Assert.Null(vm.Notice);
        }

        [Fact]
        public async Task A_refused_mark_is_put_back_and_says_why()
        {
            var vm = new TitleVm(Show().Api(), "sh1") { NoticeMs = 30 }; // no route for the POST: refused
            await vm.LoadAsync();
            await vm.ToggleWatchedAsync("sh1", true);
            Assert.Null(vm.WatchedOverride);
            Assert.NotEqual("Marked as watched", vm.Notice);
            Assert.False(string.IsNullOrEmpty(vm.Notice));
        }

        [Fact]
        public async Task Requesting_a_season_or_an_episode_sends_the_show_id_from_tmdb()
        {
            var server = Show().On("POST /requests", "{\"id\":\"r\",\"status\":\"pending\"}");
            var vm = new TitleVm(server.Api(), "sh1");
            await vm.LoadAsync();
            for (var i = 0; i < 50 && vm.Missing == null; i++) await Task.Delay(20);
            await vm.RequestSeasonAsync(4);
            await vm.RequestEpisodeAsync(1, 4);
            Assert.True(vm.IsSeasonRequested(4));
            Assert.True(vm.IsEpisodeRequested(1, 4));
            Assert.Null(vm.Requesting);
            var first = JObject.Parse(server.Bodies[server.Calls.IndexOf("POST /requests")]);
            Assert.Equal(95396L, (long)first["tmdbId"]);
            Assert.Equal("tv", (string)first["mediaType"]);
        }

        [Fact]
        public async Task A_refused_request_is_said_plainly_and_not_remembered()
        {
            var server = Show().Fail("POST /requests");
            var vm = new TitleVm(server.Api(), "sh1");
            await vm.LoadAsync();
            for (var i = 0; i < 50 && vm.Missing == null; i++) await Task.Delay(20);
            await vm.RequestSeasonAsync(4);
            Assert.Equal("Nope.", vm.RequestError);
            Assert.False(vm.IsSeasonRequested(4));
        }
    }

    public class TitleActionsVmTests
    {
        [Fact]
        public async Task The_heart_and_not_for_me_cancel_each_other()
        {
            var server = new RoutedServer().On("PUT /titles/t/favorite", "{}").On("PUT /titles/t/rating", "{}").On("DELETE /titles/t/rating", "{}").On("DELETE /titles/t/favorite", "{}");
            var vm = new TitleActionsVm(server.Api(), "t");
            vm.Sync(new TitleDetail { Id = "t", UserRating = 2 });
            Assert.True(vm.Disliked);
            await vm.ToggleFavoriteAsync(); // loving it takes the dislike off
            Assert.True(vm.Favorite);
            Assert.False(vm.Disliked);
            Assert.Contains("DELETE /titles/t/rating", server.Calls);
            await vm.ToggleDislikeAsync(); // disliking it takes the heart off
            Assert.True(vm.Disliked);
            Assert.False(vm.Favorite);
            Assert.Contains("DELETE /titles/t/favorite", server.Calls);
        }

        [Fact]
        public void A_good_rating_is_not_a_dislike()
        {
            var vm = new TitleActionsVm(new RoutedServer().Api(), "t");
            vm.Sync(new TitleDetail { UserRating = 8 });
            Assert.False(vm.Disliked);
            vm.Sync(new TitleDetail { UserRating = null });
            Assert.False(vm.Disliked);
        }

        [Fact]
        public async Task My_List_toggle_is_undone_when_it_fails()
        {
            var server = new RoutedServer().Fail("PUT /titles/t/watchlist");
            var vm = new TitleActionsVm(server.Api(), "t");
            vm.Sync(new TitleDetail { InWatchlist = false });
            await vm.ToggleWatchlistAsync();
            Assert.False(vm.InWatchlist);
        }

        [Fact]
        public async Task Reports_say_thanks_and_failures_say_why()
        {
            var server = new RoutedServer().On("POST /issues", "{}").On("GET /issues/problems", "{\"items\":[{\"key\":\"a\",\"kind\":\"audio\",\"label\":\"Wrong audio\"}]}");
            var vm = new TitleActionsVm(server.Api(), "t");
            await vm.LoadProblemsAsync();
            await vm.LoadProblemsAsync();
            Assert.Equal(1, server.Count("GET /issues/problems")); // asked once
            await vm.ReportAsync("t", vm.Problems[0], null);
            Assert.Equal("Thanks. Your report (wrong audio) was sent.", vm.Message);
            server.Fail("POST /issues");
            await vm.ReportAsync("t", vm.Problems[0], null);
            Assert.Equal("Nope.", vm.Message);
        }

        [Fact]
        public async Task Playlists_add_and_create_tell_the_person()
        {
            var server = new RoutedServer().On("GET /playlists", "[{\"id\":\"p1\",\"name\":\"A\"}]").On("POST /playlists/p1/items", "{}").On("POST /playlists", "{\"id\":\"p2\",\"name\":\"B\"}");
            var vm = new TitleActionsVm(server.Api(), "t");
            await vm.LoadPlaylistsAsync();
            Assert.Single(vm.Playlists);
            await vm.AddToPlaylistAsync("p1");
            Assert.Equal("Added to playlist", vm.Message);
            await vm.CreatePlaylistAsync("  Friday  ");
            Assert.Equal("Created \"Friday\"", vm.Message);
            var before = server.Count("POST /playlists");
            await vm.CreatePlaylistAsync("   ");
            Assert.Equal(before, server.Count("POST /playlists"));
        }

        [Fact]
        public async Task The_trailer_key_comes_from_the_server_or_a_message_says_there_is_none()
        {
            var server = new RoutedServer().On("GET /titles/t/trailer", "{\"key\":\"abc\"}");
            var vm = new TitleActionsVm(server.Api(), "t");
            Assert.Equal("abc", await vm.TrailerKeyAsync());
            var none = new TitleActionsVm(new RoutedServer().Api(), "t");
            Assert.Null(await none.TrailerKeyAsync());
            Assert.Equal("There's no trailer for this one.", none.Message);
        }

        [Fact]
        public async Task Warming_never_throws()
        {
            await new TitleActionsVm(new RoutedServer().Fail("POST /titles/t/warm").Api(), "t").WarmAsync();
        }
    }

    public class TmdbTitleVmTests
    {
        static string Read(string name) => System.IO.File.ReadAllText(System.IO.Path.Combine(Folder(), name));
        static string Folder([System.Runtime.CompilerServices.CallerFilePath] string here = "") => System.IO.Path.GetDirectoryName(here);

        static RoutedServer Server() => new RoutedServer()
            .On("GET /tmdb/tv/1399", Read("tmdb_show.json"))
            .On("GET /requests/status", "{\"enabled\":true,\"canRequest\":true}")
            .On("GET /requests/for/tv/1399", "{\"items\":[]}")
            .On("GET /wanted", "{\"items\":[]}")
            .On("GET /requests/shows/1399/seasons", "{\"tmdbId\":1399,\"seasons\":[{\"number\":1,\"episodeCount\":10,\"missing\":[{\"episode\":1,\"name\":\"Winter Is Coming\"}]}],\"requested\":{\"seasons\":[2]}}");

        [Fact]
        public async Task The_page_loads_status_requests_my_list_and_the_seasons()
        {
            var vm = new TmdbTitleVm(Server().Api(), "tv", 1399);
            await vm.LoadAsync();
            Assert.Equal("Game of Thrones", vm.Detail.Title);
            Assert.True(vm.CanRequest);
            Assert.False(vm.OnList);
            Assert.Null(vm.RequestedBy);
            Assert.Equal("Request all seasons", vm.State.Primary);
            Assert.True(vm.SeasonRequested(2));
            Assert.False(vm.SeasonRequested(1));
            Assert.Single(vm.Report.Seasons);
        }

        [Fact]
        public async Task A_title_the_library_has_after_all_skips_the_request_calls()
        {
            var server = new RoutedServer().On("GET /tmdb/movie/603", "{\"mediaType\":\"movie\",\"tmdbId\":603,\"titleId\":\"m77\",\"title\":\"The Matrix\"}");
            var vm = new TmdbTitleVm(server.Api(), "movie", 603);
            await vm.LoadAsync();
            Assert.Equal("m77", vm.Detail.TitleId);
            Assert.Equal(0, server.Count("GET /requests/status"));
        }

        [Fact]
        public async Task Request_all_asks_for_the_whole_show_and_then_says_requested()
        {
            var server = Server().On("POST /requests", "{\"id\":\"r\",\"status\":\"pending\"}");
            var vm = new TmdbTitleVm(server.Api(), "tv", 1399);
            await vm.LoadAsync();
            await vm.RequestAllAsync();
            var body = JObject.Parse(server.Bodies[server.Calls.IndexOf("POST /requests")]);
            Assert.Equal("tv", (string)body["mediaType"]);
            Assert.Null(body["seasons"]);
            Assert.Equal("Requested", vm.State.Primary);
            Assert.True(vm.WholeRequested);
            Assert.True(vm.EpisodeRequested(1, 1));
            Assert.Null(vm.Busy);
        }

        [Fact]
        public async Task When_someone_else_asked_first_request_only_puts_it_on_my_list()
        {
            var server = Server().On("GET /requests/for/tv/1399", "{\"items\":[{\"id\":\"x\",\"status\":\"searching\",\"mine\":false}]}").On("PUT /wanted/tv/1399", "{}");
            var vm = new TmdbTitleVm(server.Api(), "tv", 1399);
            await vm.LoadAsync();
            Assert.Equal("others", vm.RequestedBy);
            Assert.Equal("Requested · Notify me", vm.State.Primary);
            await vm.RequestAllAsync();
            Assert.Equal(0, server.Count("POST /requests"));
            Assert.True(vm.OnList);
            Assert.Equal("Requested · You'll be told", vm.State.Primary);
        }

        [Fact]
        public async Task A_refused_request_shows_the_servers_words_and_frees_the_button()
        {
            var server = Server().Fail("POST /requests");
            var vm = new TmdbTitleVm(server.Api(), "tv", 1399);
            await vm.LoadAsync();
            await vm.RequestSeasonAsync(1);
            Assert.Equal("Nope.", vm.Message);
            Assert.Null(vm.Busy);
            Assert.False(vm.SeasonRequested(1));
        }

        [Fact]
        public async Task Season_and_episode_requests_are_remembered()
        {
            var server = Server().On("POST /requests", "{\"status\":\"pending\"}");
            var vm = new TmdbTitleVm(server.Api(), "tv", 1399);
            await vm.LoadAsync();
            await vm.RequestSeasonAsync(1);
            await vm.RequestEpisodeAsync(3, 2);
            Assert.True(vm.SeasonRequested(1));
            Assert.True(vm.EpisodeRequested(1, 5)); // whole season 1 is asked for
            Assert.True(vm.EpisodeRequested(3, 2));
            Assert.False(vm.EpisodeRequested(3, 3));
        }

        [Fact]
        public async Task The_trailer_is_the_one_marked_trailer_else_asked_of_the_server()
        {
            var vm = new TmdbTitleVm(Server().Api(), "tv", 1399);
            await vm.LoadAsync();
            Assert.Equal("zzz999", await vm.TrailerKeyAsync()); // "Trailer" before "Teaser"
            var server = new RoutedServer().On("GET /tmdb/movie/1", "{\"mediaType\":\"movie\",\"tmdbId\":1,\"title\":\"T\"}")
                .On("GET /requests/status", "{}").On("GET /requests/for/movie/1", "{}").On("GET /wanted", "{}");
            var bare = new TmdbTitleVm(server.Api(), "movie", 1);
            await bare.LoadAsync();
            Assert.Null(await bare.TrailerKeyAsync());
            Assert.Equal("There's no trailer for this one.", bare.Message);
            server.On("GET /charts/trailer/movie/1", "{\"key\":\"k1\"}");
            Assert.Equal("k1", await bare.TrailerKeyAsync());
        }

        [Fact]
        public async Task A_page_that_cannot_load_says_so()
        {
            var vm = new TmdbTitleVm(new RoutedServer().Fail("GET /tmdb/tv/9").Api(), "tv", 9);
            await vm.LoadAsync();
            Assert.Null(vm.Detail);
            Assert.Equal("Nope.", vm.DetailError);
            Assert.False(vm.Loading);
        }
    }
}
