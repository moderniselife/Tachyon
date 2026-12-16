using System;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class TasteTests
    {
        static readonly Func<int, CancellationToken, Task> NoWait = (ms, ct) => Task.CompletedTask;

        const string Genres = "[{\"id\":\"g1\",\"name\":\"Drama\",\"art\":\"/art/g1\"},{\"id\":\"g2\",\"name\":\"Comedy\"},{\"id\":\"g3\",\"name\":\"Crime\"},{\"id\":\"g4\",\"name\":\"Horror\"}]";
        const string Nothing = "{\"needsOnboarding\":true}";
        const string Cards = "{\"items\":[{\"id\":\"s1\",\"title\":\"One\"},{\"id\":\"s2\",\"title\":\"Two\"},{\"id\":\"s3\",\"title\":\"Three\"}]}";

        [Fact]
        public async Task The_gate_asks_only_while_the_profile_has_neither_finished_nor_skipped()
        {
            Assert.True(await TasteGate.NeedsOnboardingAsync(Make.Api(new StubHandler().Json(Nothing))));
            Assert.False(await TasteGate.NeedsOnboardingAsync(Make.Api(new StubHandler().Json("{\"needsOnboarding\":false,\"onboarded\":true}"))));
            // a server that can't answer never traps someone in the set-up
            Assert.False(await TasteGate.NeedsOnboardingAsync(Make.Api(new StubHandler().Throw(new System.Net.Http.HttpRequestException("x")))));
        }

        [Fact]
        public async Task Saved_picks_decode_and_come_back_when_editing()
        {
            var taste = "{\"needsOnboarding\":false,\"onboarded\":true,\"genres\":{\"love\":[\"g1\",\"g2\",\"g3\"],\"avoid\":[\"g4\"]},\"titles\":[{\"id\":\"s1\",\"title\":\"One\"}]}";
            var h = new StubHandler().Json(Genres).Json(taste).Json(Cards);
            var vm = new TasteVm(Make.Api(h), NoWait);
            await vm.StartAsync(editing: true);
            Assert.Equal(TasteStep.Genres, vm.Step); // editing starts at the genres
            Assert.Equal(4, vm.Genres.Count);
            Assert.Equal(3, vm.Loved);
            Assert.Equal(1, vm.Avoided);
            Assert.Equal(Feel.Avoid, vm.FeelAbout("g4"));
            Assert.True(vm.IsPicked("s1"));
            Assert.Equal(3, vm.Candidates.Count);
            Assert.True(vm.CanContinueFromGenres);
            Assert.Equal("?kind=show", h.Requests[2].Uri.Query);
        }

        [Fact]
        public async Task The_first_run_starts_at_the_welcome()
        {
            var h = new StubHandler().Json(Genres).Json(Nothing).Json(Cards);
            var vm = new TasteVm(Make.Api(h), NoWait);
            await vm.StartAsync(editing: false);
            Assert.Equal(TasteStep.Welcome, vm.Step);
        }

        [Fact]
        public void Selecting_a_genre_loves_it_then_avoids_it_then_clears_it()
        {
            var vm = new TasteVm(Make.Api(new StubHandler()), NoWait);
            vm.Tap("g1");
            Assert.Equal(Feel.Love, vm.FeelAbout("g1"));
            vm.Tap("g1");
            Assert.Equal(Feel.Avoid, vm.FeelAbout("g1"));
            vm.Tap("g1");
            Assert.Equal(Feel.None, vm.FeelAbout("g1"));
            Assert.Equal(0, vm.Loved + vm.Avoided);
        }

        [Fact]
        public void Three_loved_genres_are_needed_to_carry_on_and_avoided_ones_do_not_count()
        {
            var vm = new TasteVm(Make.Api(new StubHandler()), NoWait);
            vm.Tap("a"); vm.Tap("b");
            vm.Tap("c"); vm.Tap("c");
            Assert.False(vm.CanContinueFromGenres);
            vm.Tap("d");
            Assert.True(vm.CanContinueFromGenres);
        }

        [Fact]
        public void Titles_toggle_and_three_are_needed_to_finish()
        {
            var vm = new TasteVm(Make.Api(new StubHandler()), NoWait);
            var cards = Enumerable.Range(1, 3).Select(i => new TitleCard { Id = "s" + i }).ToList();
            foreach (var c in cards) vm.Toggle(c);
            Assert.True(vm.CanFinish);
            vm.Toggle(cards[0]);
            Assert.False(vm.IsPicked("s1"));
            Assert.False(vm.CanFinish);
        }

        [Fact]
        public async Task Typing_and_switching_between_shows_and_movies_narrows_the_titles()
        {
            var h = new StubHandler().Json("{\"items\":[{\"id\":\"m1\",\"title\":\"M\"}]}").Json("{\"items\":[]}");
            var vm = new TasteVm(Make.Api(h), NoWait);
            await vm.ChooseKindAsync("movie");
            Assert.Equal("m1", vm.Candidates.Single().Id);
            Assert.Equal("?kind=movie", h.Requests[0].Uri.Query);
            await vm.OnQueryAsync(" heat ");
            Assert.Empty(vm.Candidates);
            Assert.Equal("?kind=movie&q=heat", h.Requests[1].Uri.Query);
            Assert.False(vm.CandidatesLoading);
        }

        [Fact]
        public async Task Finishing_saves_genres_and_titles_and_moves_to_done()
        {
            var h = new StubHandler().Json("{\"onboarded\":true}");
            var vm = new TasteVm(Make.Api(h), NoWait);
            vm.Tap("g1"); vm.Tap("g2"); vm.Tap("g3"); vm.Tap("g4"); vm.Tap("g4");
            foreach (var i in new[] { "s1", "s2", "s3" }) vm.Toggle(new TitleCard { Id = i });
            await vm.FinishAsync();
            Assert.Equal(TasteStep.Done, vm.Step);
            Assert.Equal("PUT", h.Requests[0].Method.Method);
            Assert.Equal("/api/v1/taste", h.Requests[0].Uri.AbsolutePath);
            var body = Newtonsoft.Json.Linq.JObject.Parse(h.Requests[0].Body);
            Assert.Equal(new[] { "g1", "g2", "g3" }, body["genres"]["love"].Select(t => (string)t));
            Assert.Equal(new[] { "g4" }, body["genres"]["avoid"].Select(t => (string)t));
            Assert.Equal(new[] { "s1", "s2", "s3" }, body["titles"].Select(t => (string)t));
            Assert.True((bool)body["done"]);
            Assert.Null(body["skip"]);
            Assert.False(vm.Saving);
        }

        [Fact]
        public async Task A_failed_save_says_so_and_stays_put()
        {
            var h = new StubHandler().Throw(new System.Net.Http.HttpRequestException("x"));
            var vm = new TasteVm(Make.Api(h), NoWait) { Step = TasteStep.Titles };
            await vm.FinishAsync();
            Assert.Equal(TasteStep.Titles, vm.Step);
            Assert.Equal("Can't reach the server.", vm.Error);
            Assert.False(vm.Saving);
        }

        [Fact]
        public async Task Skipping_sends_only_skip()
        {
            var h = new StubHandler().Json("{}");
            var vm = new TasteVm(Make.Api(h), NoWait);
            await vm.SkipAsync();
            Assert.Equal("{\"skip\":true}", h.Requests[0].Body);
        }
    }
}
