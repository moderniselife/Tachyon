using System;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class SearchTests
    {
        static readonly Func<int, CancellationToken, Task> NoWait = (ms, ct) => Task.CompletedTask;

        const string Found = "{\"items\":[{\"id\":\"t1\",\"title\":\"Severance\",\"kind\":\"show\"},{\"id\":\"t2\",\"title\":\"Sev\",\"kind\":\"movie\"}]}";
        const string Tmdb = "{\"items\":[{\"mediaType\":\"tv\",\"tmdbId\":42,\"title\":\"Severance\",\"year\":2022,\"status\":\"none\",\"titleId\":\"t1\"},{\"mediaType\":\"movie\",\"tmdbId\":7,\"title\":\"Sevens\",\"year\":2001,\"poster\":\"/p.jpg\",\"status\":\"pending\"}]}";

        [Fact]
        public async Task Typing_searches_the_library_and_shows_what_it_found()
        {
            var h = new StubHandler().Json(Found);
            var vm = new SearchVm(Make.Api(h), NoWait);
            await vm.SearchAsync("  sev ");
            Assert.Equal(SearchState.Done, vm.State);
            Assert.Equal(2, vm.Results.Count);
            Assert.Equal("/api/v1/search", h.Requests[0].Uri.AbsolutePath);
            Assert.Equal("?q=sev", h.Requests[0].Uri.Query);
            Assert.Single(h.Requests); // requests are off: no look outside
            Assert.Empty(vm.Outside);
        }

        [Fact]
        public async Task Matches_in_a_hidden_category_come_apart_and_older_servers_send_none()
        {
            var h = new StubHandler().Json("{\"items\":[],\"hidden\":[{\"id\":\"t9\",\"title\":\"Wicked: For Good\",\"kind\":\"movie\"}]}");
            var vm = new SearchVm(Make.Api(h), NoWait);
            await vm.SearchAsync("wicked");
            Assert.Empty(vm.Results);
            Assert.Single(vm.Hidden);
            Assert.False(vm.HasNothing); // the folded section still has something to open
            var old = new StubHandler().Json(Found);
            var vm2 = new SearchVm(Make.Api(old), NoWait);
            await vm2.SearchAsync("sev");
            Assert.Empty(vm2.Hidden);
        }

        [Fact]
        public async Task With_requests_on_it_also_lists_titles_the_library_does_not_have()
        {
            var h = new StubHandler().Json(Found).Json(Tmdb);
            var vm = new SearchVm(Make.Api(h), NoWait) { OutsideEnabled = true };
            await vm.SearchAsync("sev");
            Assert.Equal("/api/v1/requests/search", h.Requests[1].Uri.AbsolutePath);
            // the first TMDB match is already in the library (it has a TitleId)
            Assert.Single(vm.Outside);
            Assert.Equal("Sevens", vm.Outside[0].Title);
            Assert.False(vm.HasNothing);
        }

        [Fact]
        public async Task Looking_outside_failing_does_not_fail_the_search()
        {
            var h = new StubHandler().Json(Found).Throw(new System.Net.Http.HttpRequestException("x"));
            var vm = new SearchVm(Make.Api(h), NoWait) { OutsideEnabled = true };
            await vm.SearchAsync("sev");
            Assert.Equal(SearchState.Done, vm.State);
            Assert.Null(vm.Error);
            Assert.Empty(vm.Outside);
        }

        [Fact]
        public async Task Nothing_found_anywhere_is_nothing()
        {
            var h = new StubHandler().Json("{\"items\":[]}");
            var vm = new SearchVm(Make.Api(h), NoWait);
            await vm.SearchAsync("zzz");
            Assert.True(vm.HasNothing);
        }

        [Fact]
        public async Task A_failed_search_says_what_happened()
        {
            var h = new StubHandler().Throw(new System.Net.Http.HttpRequestException("x"));
            var vm = new SearchVm(Make.Api(h), NoWait);
            await vm.SearchAsync("a");
            Assert.Equal(SearchState.Failed, vm.State);
            Assert.Equal("Can't reach the server.", vm.Error);
        }

        [Fact]
        public async Task Clearing_the_box_goes_back_to_discover_without_asking_the_server()
        {
            var h = new StubHandler().Json(Found);
            var vm = new SearchVm(Make.Api(h), NoWait);
            await vm.SearchAsync("sev");
            await vm.SearchAsync("   ");
            Assert.Equal(SearchState.Idle, vm.State);
            Assert.Empty(vm.Results);
            Assert.Single(h.Requests);
        }

        [Fact]
        public async Task A_newer_search_overtakes_an_older_one_that_is_still_waiting()
        {
            var release = new TaskCompletionSource<bool>();
            var first = true;
            Func<int, CancellationToken, Task> wait = async (ms, ct) =>
            {
                if (first) { first = false; await Task.Delay(Timeout.Infinite, ct); }
                await release.Task;
            };
            var h = new StubHandler().Json(Found);
            var vm = new SearchVm(Make.Api(h), wait);
            var older = vm.SearchAsync("s");
            var newer = vm.SearchAsync("se");
            release.SetResult(true);
            await Task.WhenAll(older, newer);
            Assert.Single(h.Requests);
            Assert.Equal("?q=se", h.Requests[0].Uri.Query);
            Assert.Equal("se", vm.Query);
        }

        [Fact]
        public async Task The_search_key_skips_the_wait()
        {
            var waited = false;
            var h = new StubHandler().Json(Found);
            var vm = new SearchVm(Make.Api(h), (ms, ct) => { waited = true; return Task.CompletedTask; });
            await vm.SearchAsync("sev", immediate: true);
            Assert.False(waited);
        }

        // ---- Discover ----

        const string Page0 = "{\"pick\":{\"id\":\"p1\",\"title\":\"Tonight\",\"reason\":\"Because you liked X\"},\"genres\":[{\"id\":\"g1\",\"name\":\"Drama\"},{\"id\":\"g2\",\"name\":\"Comedy\"}],\"personalised\":true," +
            "\"rows\":[{\"id\":\"r1\",\"title\":\"Row one\",\"items\":[{\"id\":\"a\",\"title\":\"A\",\"reason\":\"Because you liked Severance\"}]},{\"id\":\"r2\",\"title\":\"Row two\",\"style\":\"landscape\",\"items\":[]}]," +
            "\"requestRows\":[{\"id\":\"q0\",\"title\":\"Start\",\"after\":0},{\"id\":\"q1\",\"title\":\"After one\",\"after\":1,\"items\":[{\"mediaType\":\"movie\",\"tmdbId\":5,\"title\":\"M\"}]},{\"id\":\"q9\",\"title\":\"End\",\"after\":9}]}";

        [Fact]
        public async Task Discover_decodes_and_puts_the_request_rows_among_the_library_rows()
        {
            var h = new StubHandler().Json(Page0);
            var vm = new SearchVm(Make.Api(h), NoWait);
            await vm.LoadDiscoverAsync();
            Assert.Equal("/api/v1/discover", h.Requests[0].Uri.AbsolutePath);
            Assert.Equal("", h.Requests[0].Uri.Query);
            var p = vm.Discover;
            Assert.True(p.Personalised);
            Assert.Equal("Because you liked X", p.Pick.Reason);
            Assert.Equal("Because you liked Severance", p.Rows[0].Items[0].Reason);
            Assert.True(p.Rows[1].Landscape);
            Assert.Equal(new[] { "request-q0", "library-r1", "request-q1", "library-r2", "request-q9" }, p.Sections().Select(s => s.Key));
            Assert.Equal(5, p.RequestRows[1].Items[0].TmdbId);
        }

        [Fact]
        public async Task Genre_something_else_and_surprise_ask_for_the_right_page()
        {
            var h = new StubHandler().Json(Page0).Json(Page0).Json(Page0).Json(Page0);
            var vm = new SearchVm(Make.Api(h), NoWait, n => n - 1);
            await vm.LoadDiscoverAsync();
            await vm.ChooseGenreAsync("g1");
            Assert.Equal("?genre=g1", h.Requests[1].Uri.Query);
            await vm.NextPickAsync();
            Assert.Equal("?pick=1&genre=g1", h.Requests[2].Uri.Query);
            await vm.SurpriseAsync();
            Assert.Equal("?pick=11&genre=g2", h.Requests[3].Uri.Query);
            Assert.Equal("g2", vm.Genre);
        }

        [Fact]
        public async Task A_failure_after_a_page_is_shown_keeps_the_page_and_a_first_failure_shows()
        {
            var h = new StubHandler().Throw(new System.Net.Http.HttpRequestException("x")).Json(Page0).Throw(new System.Net.Http.HttpRequestException("x"));
            var vm = new SearchVm(Make.Api(h), NoWait);
            await vm.LoadDiscoverAsync();
            Assert.Equal("Can't reach the server.", vm.DiscoverError);
            Assert.False(vm.DiscoverLoading);
            await vm.LoadDiscoverAsync();
            Assert.Null(vm.DiscoverError);
            await vm.NextPickAsync();
            Assert.Null(vm.DiscoverError);
            Assert.NotNull(vm.Discover);
        }

        [Fact]
        public async Task Not_interested_tells_the_server_then_shows_another_pick()
        {
            var h = new StubHandler().Empty().Json(Page0);
            var vm = new SearchVm(Make.Api(h), NoWait);
            await vm.NotInterestedAsync("p1");
            Assert.Equal("/api/v1/titles/p1/not-interested", h.Requests[0].Uri.AbsolutePath);
            Assert.Equal("POST", h.Requests[0].Method.Method);
            Assert.Equal("?pick=1", h.Requests[1].Uri.Query);
        }

        [Fact]
        public async Task An_opened_discover_card_is_reported_and_a_failure_is_ignored()
        {
            var h = new StubHandler().Empty().Throw(new System.Net.Http.HttpRequestException("x"));
            var api = Make.Api(h);
            await api.RecordDiscoverOpenAsync("a");
            Assert.Contains("\"titleId\":\"a\"", h.Requests[0].Body);
            Assert.Contains("\"source\":\"discover\"", h.Requests[0].Body);
            await api.RecordDiscoverOpenAsync("b");
        }

        [Fact]
        public void The_tmdb_route_argument_names_the_kind_and_the_id()
        {
            Assert.Equal("tv:1399", SearchRoutes.TmdbArg("tv", 1399));
        }
    
        [Fact]
        public void Scores_exact_then_starts_with_then_contains()
        {
            Assert.Equal(0, SearchMix.Score("ted", "Ted"));
            Assert.Equal(1, SearchMix.Score("ted", "Ted: The Animated Series"));
            Assert.Equal(2, SearchMix.Score("ted", "Bill & Ted"));
            Assert.Equal(3, SearchMix.Score("ted", "Something else"));
            Assert.Equal(0, SearchMix.Score("amelie", "Am\u00E9lie"));
        }

        [Fact]
        public void Mixes_library_and_not_in_library_titles_best_match_first_library_first_on_a_tie()
        {
            var library = new[] { new TitleCard { Id = "1", Title = "Ted Lasso" }, new TitleCard { Id = "2", Title = "Bill and Ted" } };
            var outside = new[]
            {
                new OutsideHit { TmdbId = 1, MediaType = "tv", Title = "Ted: The Animated Series" },
                new OutsideHit { TmdbId = 2, Title = "Ted" },
                new OutsideHit { TmdbId = 3, Title = "Ted Lasso", TitleId = "1" },
                new OutsideHit { TmdbId = 4, Title = "Ted Two", Status = "pending" },
            };
            var mixed = SearchMix.Titles(library, outside, "ted");
            Assert.Equal(new[] { "Ted", "Ted Lasso", "Ted: The Animated Series", "Ted Two", "Bill and Ted" }, mixed.Select(e => e.Title).ToArray());
            Assert.Equal(new[] { "request", "play", "request", "requested", "play" }, mixed.Select(e => e.Pill).ToArray());
        }

        [Fact]
        public async Task The_search_mixes_what_the_library_found_with_what_it_does_not_have()
        {
            var h = new StubHandler().Json(Found).Json(Tmdb);
            var vm = new SearchVm(Make.Api(h), NoWait) { OutsideEnabled = true };
            await vm.SearchAsync("sev");
            // Severance (exact "sev"? no: starts with), Sev (exact) first, then Severance, then Sevens
            Assert.Equal(new[] { "Sev", "Severance", "Sevens" }, vm.Mixed.Select(e => e.Title).ToArray());
        }

        [Fact]
        public void The_chip_plays_what_the_library_has_and_asks_for_the_rest()
        {
            var film = new SearchEntry { Outside = new OutsideHit { TmdbId = 1, MediaType = "movie", Title = "Ted" } };
            var show = new SearchEntry { Outside = new OutsideHit { TmdbId = 2, MediaType = "tv", Title = "Ted: The Animated Series" } };
            var artist = new SearchEntry { AskArtist = new RqMusicArtist { Mbid = "a", Name = "Ted" } };
            var album = new SearchEntry { AskAlbum = new RqMusicAlbum { Mbid = "b", Title = "Ted", Artist = "X" } };
            var have = new SearchEntry { Library = new TitleCard { Id = "1", Title = "Ted" } };
            Assert.Equal(ChipAction.Play, SearchChips.ActionFor(have, true));
            Assert.Equal(ChipAction.RequestNow, SearchChips.ActionFor(film, true));
            Assert.Equal(ChipAction.OpenPage, SearchChips.ActionFor(show, true));
            Assert.Equal(ChipAction.OpenPage, SearchChips.ActionFor(artist, true));
            Assert.Equal(ChipAction.RequestNow, SearchChips.ActionFor(album, true));
            Assert.Equal(ChipAction.None, SearchChips.ActionFor(film, false));
            Assert.Equal("Play Ted", SearchChips.Label(have));
            Assert.Equal("Request Ted", SearchChips.Label(film));
            Assert.Equal("e1", SearchChips.PlayTargetId(true, "s1", "e1"));
            Assert.Equal("s1", SearchChips.PlayTargetId(true, "s1", null));
            Assert.Equal("m1", SearchChips.PlayTargetId(false, "m1", "x"));
        }

        [Fact]
        public async Task Requesting_a_film_posts_it_and_the_chip_stays_requested()
        {
            var h = new StubHandler().Json("{\"id\":\"r1\",\"status\":\"pending\"}");
            var vm = new SearchVm(Make.Api(h), NoWait);
            var e = new SearchEntry { Outside = new OutsideHit { TmdbId = 7, MediaType = "movie", Title = "Ted" } };
            Assert.Equal("request", e.Pill);
            Assert.True(await vm.RequestAsync(e));
            Assert.Equal("/api/v1/requests", h.Requests[0].Uri.AbsolutePath);
            Assert.Equal("requested", e.Pill);
            Assert.False(await vm.RequestAsync(e)); // already asked: nothing more is sent
            Assert.Single(h.Requests);
        }

        [Fact]
        public async Task A_request_that_fails_says_so_and_stays_a_request()
        {
            var h = new StubHandler().Throw(new System.Net.Http.HttpRequestException("x"));
            var vm = new SearchVm(Make.Api(h), NoWait);
            var e = new SearchEntry { Outside = new OutsideHit { TmdbId = 7, MediaType = "movie", Title = "Ted" } };
            Assert.False(await vm.RequestAsync(e));
            Assert.Equal("request", e.Pill);
            Assert.False(string.IsNullOrEmpty(vm.RequestError));
        }

        [Fact]
        public async Task A_show_is_not_requested_in_one_tap()
        {
            var h = new StubHandler();
            var vm = new SearchVm(Make.Api(h), NoWait);
            var e = new SearchEntry { Outside = new OutsideHit { TmdbId = 2, MediaType = "tv", Title = "Ted" } };
            Assert.False(await vm.RequestAsync(e));
            Assert.Empty(h.Requests);
        }

        [Fact]
        public void Music_and_books_mix_the_library_with_what_can_be_requested()
        {
            var artists = SearchMix.Artists(new[] { new ArtistCard { Id = "1", Name = "Ted" } }, new[] { new RqMusicArtist { Mbid = "m", Name = "Ted" }, new RqMusicArtist { Mbid = "n", Name = "Teddy" } }, "ted");
            Assert.Equal(new[] { "play", "request" }, artists.Select(a => a.Pill).ToArray()); // the duplicate name is left out
            var books = SearchMix.Books(new[] { new BookCard { Id = "b", Title = "Dune", Author = "Frank Herbert" } }, new[] { new RqBookHit { Work = "w", Title = "Dune", Author = "Frank Herbert" }, new RqBookHit { Work = "x", Title = "Dune Messiah", Author = "Frank Herbert" } }, "ebook", "dune");
            Assert.Equal(new[] { "Dune", "Dune Messiah" }, books.Select(b => b.Title).ToArray());
            Assert.Equal(new[] { "play", "request" }, books.Select(b => b.Pill).ToArray());
        }

        [Fact]
        public async Task A_search_narrowed_by_category_asks_for_it_and_leaves_out_what_the_library_lacks()
        {
            var h = new StubHandler()
                .Json("{\"groups\":[{\"id\":\"genres\",\"name\":\"Genres\",\"items\":[{\"id\":\"anime\",\"name\":\"Anime\",\"count\":4}]}]}")
                .Json("{\"items\":[{\"id\":\"t1\",\"title\":\"Cartoon\",\"kind\":\"movie\"}]}");
            var vm = new SearchVm(Make.Api(h), NoWait) { OutsideEnabled = true };
            await vm.LoadPillsAsync();
            Assert.Equal("anime", vm.Pills.Single().Id);
            await vm.ToggleCategoryAsync("anime");
            Assert.Equal(new[] { "anime" }, vm.Categories.ToArray());
            await vm.SearchAsync("cartoon", true);
            Assert.Equal("?q=cartoon&categories=anime", h.Requests[1].Uri.Query);
            Assert.Equal(2, h.Requests.Count); // TMDB isn't asked: it has no categories
            Assert.Single(vm.Results);
        }
    }
}
