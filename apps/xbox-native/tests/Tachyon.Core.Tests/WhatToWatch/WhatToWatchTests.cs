using System.Linq;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class WhatToWatchTests
    {
        const string Answer = @"{""picks"":[
            {""id"":""1"",""kind"":""movie"",""title"":""One"",""meta"":""2015"",""art"":{""poster"":""/p""},""reason"":""Because you loved X. A cozy pick, easy to settle into."",""detail"":""1 h 24 min"",""overview"":""About it.""},
            {""id"":""2"",""kind"":""show"",""title"":""Two"",""detail"":""8 episodes · 7 h"",""reason"":""Picked for you.""},
            {""id"":""3"",""title"":""Three"",""reason"":""r""},{""id"":""4"",""title"":""Four"",""reason"":""r""},{""id"":""5"",""title"":""Five"",""reason"":""r""},{""id"":""6"",""title"":""Six"",""reason"":""r""}],
          ""loosened"":[""time""],
          ""shelves"":[{""id"":""started"",""title"":""Ones you started and forgot"",""subtitle"":""Pick up where you left off"",""style"":""poster"",""items"":[{""id"":""9"",""title"":""Half"",""reason"":""Last watched 30 days ago""}]}],
          ""personalised"":true}";

        [Fact]
        public void The_answer_decodes()
        {
            var d = TachyonJson.Deserialize<WhatToWatchData>(Answer);
            Assert.Equal(6, d.Picks.Count);
            Assert.Equal("1 h 24 min", d.Picks[0].Detail);
            Assert.Equal("About it.", d.Picks[0].Overview);
            Assert.Equal("/p", d.Picks[0].Art.Poster);
            Assert.Equal(new[] { "time" }, d.Loosened);
            Assert.Equal("Ones you started and forgot", d.Shelves[0].Title);
            Assert.Equal("Last watched 30 days ago", d.Shelves[0].Items[0].Reason);
            // an older or emptier answer still decodes
            var none = TachyonJson.Deserialize<WhatToWatchData>("{}");
            Assert.Empty(none.Picks);
            Assert.Empty(none.Shelves);
        }

        [Fact]
        public void Answers_become_the_query_and_skipped_ones_are_left_out()
        {
            Assert.Equal("", new WhatAnswers().QueryText());
            var a = new WhatAnswers { Kind = "movie", Mood = "cozy", Time = "quick", Audience = "family" };
            a.Like.Add("4"); a.Like.Add("5");
            a.Exclude.Add("7");
            Assert.Equal("kind=movie&mood=cozy&time=quick&audience=family&like=4,5&exclude=7", a.QueryText());
            Assert.Equal("kind=show", new WhatAnswers { Kind = "show" }.QueryText());
        }

        [Fact]
        public void The_time_options_follow_film_or_show()
        {
            Assert.Equal(new[] { "Under 90 minutes", "A full film", "No limit" }, WhatToWatchLogic.Times("movie").Select(o => o.Label));
            var show = WhatToWatchLogic.Times("show");
            Assert.Equal(new[] { "quick", "weekend", "long", null }, show.Select(o => o.Value));
            Assert.Equal("Episodes under 30 minutes", show[0].Caption);
            Assert.Equal(new[] { "quick", "weekend", null }, WhatToWatchLogic.Times(null).Select(o => o.Value));
            Assert.Equal(9, WhatToWatchLogic.Moods.Count);
            Assert.Equal(new[] { "solo", "partner", "family" }, WhatToWatchLogic.Audiences.Select(o => o.Value));
        }

        [Fact]
        public void Something_else_goes_round_and_the_posters_follow_the_big_pick()
        {
            Assert.Equal(1, WhatToWatchLogic.NextOffset(0, 6));
            Assert.Equal(0, WhatToWatchLogic.NextOffset(5, 6));
            Assert.Equal(0, WhatToWatchLogic.NextOffset(0, 0));
            Assert.Equal(new[] { 1, 2, 3, 4 }, WhatToWatchLogic.PosterIndexes(0, 6));
            Assert.Equal(new[] { 5, 0, 1, 2 }, WhatToWatchLogic.PosterIndexes(4, 6));
            Assert.Equal(new[] { 1 }, WhatToWatchLogic.PosterIndexes(0, 2));
            Assert.Empty(WhatToWatchLogic.PosterIndexes(0, 1));
        }

        [Fact]
        public void Loosened_answers_are_named()
        {
            Assert.Null(WhatToWatchLogic.LoosenedNote(new string[0]));
            Assert.Equal("Nothing fit that exactly, so I set aside the time.", WhatToWatchLogic.LoosenedNote(new[] { "time" }));
            Assert.Equal("Nothing fit that exactly, so I set aside the mood.", WhatToWatchLogic.LoosenedNote(new[] { "mood" }));
            Assert.Equal("Nothing fit that exactly, so I set aside the time and the mood.", WhatToWatchLogic.LoosenedNote(new[] { "time", "mood" }));
        }

        [Fact]
        public async Task The_questions_lead_to_one_request_with_the_answers()
        {
            var h = new StubHandler().Json(Answer).Json(Answer);
            var vm = new WhatToWatchVm(Make.Api(h));
            await vm.StartAsync();
            Assert.Equal("/api/v1/what-to-watch", h.Requests[0].Uri.AbsolutePath);
            Assert.Equal("", h.Requests[0].Uri.Query);
            Assert.Equal("Ones you started and forgot", vm.First.Shelves[0].Title);

            vm.Choose(WhatStep.Kind, "show");
            Assert.Equal(WhatStep.Mood, vm.Step);
            vm.Choose(WhatStep.Mood, null);
            vm.Choose(WhatStep.Time, "weekend");
            Assert.Equal(WhatStep.Audience, vm.Step);
            vm.Choose(WhatStep.Audience, "partner");
            await Task.Delay(100);
            Assert.Equal(WhatStep.Results, vm.Step);
            Assert.Equal("?kind=show&time=weekend&audience=partner", h.Requests[1].Uri.Query);
            Assert.Equal("One", vm.Big.Title);
            Assert.Equal(4, vm.Posters.Count);
        }

        [Fact]
        public async Task Like_and_not_this_ask_again_and_start_from_the_first_pick()
        {
            var h = new StubHandler().Json(Answer).Json(Answer).Json(Answer);
            var vm = new WhatToWatchVm(Make.Api(h));
            await vm.SurpriseAsync();
            Assert.Equal(WhatStep.Results, vm.Step);
            vm.SomethingElse();
            Assert.Equal("Two", vm.Big.Title);
            await vm.MoreLikeAsync("3");
            Assert.Equal(0, vm.Offset);
            await vm.NotThisAsync("5");
            Assert.EndsWith("?like=3&exclude=5", h.Requests[2].Uri.Query.Replace("%2C", ","));
            Assert.True(vm.Back());
            Assert.Equal(WhatStep.Kind, vm.Step);
            Assert.False(vm.Back());
        }

        [Fact]
        public async Task A_failed_answer_says_what_to_do()
        {
            var h = new StubHandler().Throw(new System.Net.Http.HttpRequestException("down"));
            var vm = new WhatToWatchVm(Make.Api(h));
            await vm.SurpriseAsync();
            Assert.Equal("We couldn't load suggestions. Check your connection and try again.", vm.Error);
            Assert.Null(vm.Big);
        }
    }
}
