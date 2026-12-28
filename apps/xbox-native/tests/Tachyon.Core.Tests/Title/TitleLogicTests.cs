using System.Collections.Generic;
using System.Linq;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests.Title
{
    public class TitleLogicTests
    {
        static TitleCard Ep(int n, string id = null) => new TitleCard { Id = id ?? "e" + n, Kind = "episode", EpisodeNumber = n, Title = "Ep " + n };
        static TitleMissingEpisode Gap(int n) => new TitleMissingEpisode { Episode = n };

        [Fact]
        public void Focus_stays_on_the_control_that_is_still_there()
        {
            var order = new[] { "play", "season:1:request", "season:2:request" };
            Assert.Equal("season:1:request", TitleLogic.FocusKeyAfterRebuild(order, "season:1:request", order.Contains));
        }

        [Fact]
        public void Focus_moves_down_to_the_next_control_when_a_Request_button_turns_into_Requested()
        {
            var order = new[] { "play", "season:1:request", "season:2:request", "about" };
            var now = new[] { "play", "season:2:request", "about" };
            Assert.Equal("season:2:request", TitleLogic.FocusKeyAfterRebuild(order, "season:1:request", now.Contains));
            // the last one before the end of the list: whatever is left below it
            Assert.Equal("about", TitleLogic.FocusKeyAfterRebuild(order, "season:2:request", new[] { "play", "about" }.Contains));
            // nothing below survives, or the key was never known: no answer, the caller uses its default
            Assert.Null(TitleLogic.FocusKeyAfterRebuild(order, "about", new[] { "play" }.Contains));
            Assert.Null(TitleLogic.FocusKeyAfterRebuild(order, "nope", now.Contains));
            Assert.Null(TitleLogic.FocusKeyAfterRebuild(order, null, now.Contains));
        }

        [Fact]
        public void Missing_episodes_are_placed_before_the_first_later_episode()
        {
            var slots = TitleLogic.Slots(new[] { Ep(1), Ep(3), Ep(6) }, new[] { Gap(7), Gap(2), Gap(4), Gap(3) });
            var order = slots.Select(s => s.Episode != null ? "have" + s.Episode.EpisodeNumber : "gap" + s.Gap.Episode).ToList();
            // 3 is in the library, so its gap is ignored; 7 comes after the last one
            Assert.Equal(new[] { "have1", "gap2", "have3", "gap4", "have6", "gap7" }, order);
        }

        [Fact]
        public void Slots_with_no_gaps_are_just_the_episodes()
        {
            var slots = TitleLogic.Slots(new[] { Ep(1), Ep(2) }, null);
            Assert.All(slots, s => Assert.NotNull(s.Episode));
            Assert.Equal(2, slots.Count);
            Assert.Empty(TitleLogic.Slots(null, new List<TitleMissingEpisode>()));
        }

        [Fact]
        public void The_play_button_says_resume_when_something_was_started()
        {
            Assert.Equal("Play", TitleLogic.HeroLabel(null, "Play"));
            Assert.Equal("Resume S02 E01", TitleLogic.HeroLabel(new TitleCard { Code = "S02 E01", PositionMs = 5 }, "Play"));
            Assert.Equal("Play S01 E01", TitleLogic.HeroLabel(new TitleCard { Code = "S01 E01", PositionMs = 0 }, "Play"));
            Assert.Equal("Play", TitleLogic.HeroLabel(new TitleCard { PositionMs = null }, "x"));
        }

        [Fact]
        public void Play_opens_the_next_episode_or_the_movie()
        {
            Assert.Equal("e3", TitleLogic.PlayTarget(new TitleDetail { Id = "s", Kind = "show", Next = new TitleCard { Id = "e3" } }));
            Assert.Equal("m1", TitleLogic.PlayTarget(new TitleDetail { Id = "m1", Kind = "movie" }));
            Assert.Null(TitleLogic.PlayTarget(new TitleDetail { Id = "s", Kind = "show" }));
        }

        [Theory]
        [InlineData(7860000L, "2h 11m")]
        [InlineData(7200000L, "2h")]
        [InlineData(1500000L, "25m")]
        [InlineData(0L, null)]
        public void Runtime_reads_like_the_other_apps(long ms, string expected) => Assert.Equal(expected, TitleLogic.Runtime(ms));

        [Fact]
        public void Time_left_rounds_up_and_is_at_least_a_minute()
        {
            Assert.Equal("14 min left", TitleLogic.Left(3000000, 2200001));
            Assert.Equal("1 min left", TitleLogic.Left(3000000, 2999999));
            Assert.Null(TitleLogic.Left(null, 5));
            Assert.Null(TitleLogic.Left(0, 0));
        }

        [Fact]
        public void Stars_map_to_the_one_to_ten_rating()
        {
            Assert.Equal(0, TitleLogic.StarsOf(null));
            Assert.Equal(1, TitleLogic.StarsOf(2));
            Assert.Equal(1, TitleLogic.StarsOf(1));
            Assert.Equal(5, TitleLogic.StarsOf(10));
            Assert.Equal(8, TitleLogic.RatingOfStars(4));
            Assert.Equal("★★☆☆☆", TitleLogic.StarText(2));
        }

        static TitleVersion V(string id, string label, string edition = null, bool preferred = false, long size = 58200000000)
            => new TitleVersion { FileId = id, Label = label, Edition = edition, Preferred = preferred, Size = size };

        [Fact]
        public void Versions_pick_the_preferred_one_and_send_only_a_different_choice()
        {
            var vs = new List<TitleVersion> { V("a", "1080p"), V("b", "4K HDR10 · Remux", preferred: true), V("c", "720p", "Director's Cut") };
            Assert.Equal("b", TitleLogic.DefaultVersion(vs).FileId);
            Assert.Equal("c", TitleLogic.ResolveVersion(vs, "c").FileId);
            Assert.Equal("b", TitleLogic.ResolveVersion(vs, "gone").FileId);
            Assert.Null(TitleLogic.FileToSend(vs, null));
            Assert.Null(TitleLogic.FileToSend(vs, "b"));
            Assert.Equal("a", TitleLogic.FileToSend(vs, "a"));
            Assert.Null(TitleLogic.FileToSend(new List<TitleVersion> { V("a", "1080p") }, "a"));
            Assert.Equal("4K HDR10 · Remux · 58.2 GB", TitleLogic.VersionText(vs[1]));
        }

        [Fact]
        public void Versions_are_grouped_by_edition_in_order()
        {
            var vs = new List<TitleVersion> { V("a", "x"), V("c", "y", "Extended"), V("b", "z") };
            var g = TitleLogic.GroupByEdition(vs);
            Assert.Equal(new[] { "Standard", "Extended" }, g.Select(x => x.Name).ToArray());
            Assert.Equal(new[] { "a", "b" }, g[0].Versions.Select(v => v.FileId).ToArray());
        }

        [Fact]
        public void More_and_Report_apply_to_the_film_or_the_season_and_the_show()
        {
            var movie = new TitleDetail { Id = "m", Kind = "movie" };
            Assert.Equal("this film", TitleLogic.Targets(movie, null).Single().Value);
            var show = new TitleDetail { Id = "sh", Kind = "show", Seasons = new List<TitleCard> { new TitleCard { Id = "s2", Number = 2 } } };
            var t = TitleLogic.Targets(show, "s2");
            Assert.Equal(new[] { "s2", "sh" }, t.Select(x => x.Key).ToArray());
            Assert.Equal("season 2", t[0].Value);
            Assert.Equal("the whole show", t[1].Value);
            Assert.Single(TitleLogic.Targets(show, "none"));
        }

        [Fact]
        public void The_season_shown_first_is_the_one_with_the_next_episode()
        {
            var d = new TitleDetail
            {
                Seasons = new List<TitleCard> { new TitleCard { Id = "s1", Number = 1 }, new TitleCard { Id = "s2", Number = 2 } },
                Next = new TitleCard { SeasonNumber = 2 },
            };
            Assert.Equal("s2", TitleLogic.PickSeason(d, null).Id);
            Assert.Equal("s1", TitleLogic.PickSeason(d, new TitleCard { Id = "s1" }).Id);
            d.Next = null;
            Assert.Equal("s1", TitleLogic.PickSeason(d, null).Id);
            Assert.Null(TitleLogic.PickSeason(new TitleDetail(), null));
        }

        [Fact]
        public void Request_words_follow_the_open_requests()
        {
            var reqs = new List<TitleOpenRequest>
            {
                new TitleOpenRequest { Status = "declined", Mine = true },
                new TitleOpenRequest { Status = "searching", Mine = false },
                new TitleOpenRequest { Status = "sent", Mine = false, Seasons = new List<int> { 2 } },
            };
            Assert.Equal("others", TitleLogic.RequestedBy(reqs, false));
            // for a show only a request for the whole show counts
            Assert.Equal("others", TitleLogic.RequestedBy(reqs, true));
            Assert.Equal("searching", TitleLogic.RequestStatus(reqs, true));
            reqs.Add(new TitleOpenRequest { Status = "pending", Mine = true });
            Assert.Equal("mine", TitleLogic.RequestedBy(reqs, true));
            Assert.Equal("pending", TitleLogic.RequestStatus(reqs, true));
            Assert.Null(TitleLogic.RequestedBy(new List<TitleOpenRequest>(), true));
            Assert.Null(TitleLogic.RequestedBy(new[] { new TitleOpenRequest { Seasons = new List<int> { 1 } } }, true));
            Assert.Equal("Waiting for approval", TitleLogic.RequestStatusLabel("pending"));
            Assert.Equal("Weird", TitleLogic.RequestStatusLabel("weird"));
        }

        [Fact]
        public void The_request_button_and_status_follow_who_asked()
        {
            var none = TmdbRequestState.Of("tv", null, false);
            Assert.Equal("Request all seasons", none.Primary);
            Assert.False(none.PrimaryDone);
            Assert.Equal("Not in your library yet", none.Status);
            Assert.Equal("Request", TmdbRequestState.Of("movie", null, false).Primary);
            Assert.Equal("On your list: you'll be told when it's here", TmdbRequestState.Of("movie", null, true).Status);

            var mine = TmdbRequestState.Of("movie", "mine", false, null, "searching");
            Assert.Equal("Requested", mine.Primary);
            Assert.True(mine.PrimaryDone);
            Assert.Equal("Searching", mine.Status);

            var others = TmdbRequestState.Of("movie", "others", false);
            Assert.Equal("Requested · Notify me", others.Primary);
            Assert.False(others.PrimaryDone);
            var othersListed = TmdbRequestState.Of("movie", "others", true, null, "pending");
            Assert.Equal("Requested · You'll be told", othersListed.Primary);
            Assert.True(othersListed.PrimaryDone);
            Assert.Equal("Requested by someone else: Waiting for approval", othersListed.Status);

            // Request just answered
            Assert.Equal(TmdbRequestState.Who.Mine, TmdbRequestState.Of("movie", null, false, "pending").Requested);
            Assert.Equal(TmdbRequestState.Who.Others, TmdbRequestState.Of("movie", null, true, "watching").Requested);
        }

        [Fact]
        public void Facts_become_labelled_rows_and_skip_what_is_empty()
        {
            var f = new TitleFacts { Status = "Ended", Networks = { "HBO" }, OriginalLanguage = "en", SpokenLanguages = { "en", "fr" }, Countries = { "US", "GB" } };
            var rows = TitleLogic.FactRows(f);
            Assert.Equal(new[] { "Status", "Network", "Original language", "Spoken languages", "Country" }, rows.Select(r => r.Key).ToArray());
            Assert.Equal("English", rows[2].Value);
            Assert.Equal("English, French", rows[3].Value);
            Assert.Equal("United States, United Kingdom", rows[4].Value);
            Assert.Empty(TitleLogic.FactRows(new TitleFacts()));
            Assert.Equal("ZZQ", TitleLogic.CountryName("zzq"));
        }

        [Fact]
        public void Certification_prefers_this_country_then_US_then_GB()
        {
            var c = new Dictionary<string, string> { { "DE", "16" }, { "US", "TV-MA" }, { "GB", "18" } };
            Assert.Equal("16", TitleLogic.Certification(c, "de"));
            Assert.Equal("TV-MA", TitleLogic.Certification(c, "FR"));
            Assert.Equal("18", TitleLogic.Certification(new Dictionary<string, string> { { "GB", "18" }, { "FR", "" } }, "FR"));
            Assert.Equal("12", TitleLogic.Certification(new Dictionary<string, string> { { "JP", "12" } }, "FR"));
            Assert.Null(TitleLogic.Certification(new Dictionary<string, string>(), "FR"));
        }

        [Fact]
        public void The_tmdb_route_parameter_round_trips()
        {
            var arg = TitleRoutes.TmdbArg("tv", 1399);
            Assert.Equal("tv:1399", arg);
            Assert.True(TitleRoutes.TryParseTmdbArg(arg, out var media, out var id));
            Assert.Equal("tv", media);
            Assert.Equal(1399L, id);
            Assert.Equal("movie:5", TitleRoutes.TmdbArg("anything", 5));
            Assert.False(TitleRoutes.TryParseTmdbArg("book:5", out _, out _));
            Assert.False(TitleRoutes.TryParseTmdbArg("tv:x", out _, out _));
            Assert.False(TitleRoutes.TryParseTmdbArg("tv:-4", out _, out _));
            Assert.False(TitleRoutes.TryParseTmdbArg(null, out _, out _));
        }

        [Fact]
        public void Shuffle_asks_for_a_random_queue_of_the_show()
        {
            var r = TitlePlayRequest.ShuffleOf("sh1");
            Assert.Equal("sh1", r.TitleId);
            Assert.True(r.Queue.Shuffle);
            Assert.Equal("sh1", r.Queue.TitleId);
            Assert.Null(TitlePlayRequest.For("m1", "").FileId);
            Assert.Equal("f2", TitlePlayRequest.For("m1", "f2").FileId);
        }

        [Fact]
        public void A_plain_play_is_just_the_title_id_and_anything_more_is_the_whole_request()
        {
            Assert.Equal("m1", TitlePlayRequest.For("m1").ToRouteParameter());
            var withFile = TitlePlayRequest.For("m1", "f2");
            Assert.Same(withFile, withFile.ToRouteParameter());
            var shuffle = TitlePlayRequest.ShuffleOf("sh1");
            Assert.Same(shuffle, shuffle.ToRouteParameter());
            Assert.Equal("tmdb", TitleRoutes.Tmdb);
        }
    }
}
