using System.Linq;
using System.Net;
using System.Net.Http;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests.Title
{
    public class TitleApiTests
    {
        static string Read(string name) => System.IO.File.ReadAllText(System.IO.Path.Combine(Folder(), name));
        static string Folder([System.Runtime.CompilerServices.CallerFilePath] string here = "") => System.IO.Path.GetDirectoryName(here);

        [Fact]
        public async Task A_show_decodes_with_its_next_episode_seasons_and_facts()
        {
            var h = new StubHandler().Json(Read("show_detail.json"));
            var d = await Make.Api(h).TitleDetailAsync("sh1");
            Assert.Equal("/api/v1/titles/sh1", h.Requests[0].PathAndQuery);
            Assert.Equal("Severance", d.Title);
            Assert.Equal("Resume S02 E01", TitleLogic.HeroLabel(d.Next, "Play"));
            Assert.Equal(2, d.Seasons.Count);
            Assert.True(d.InWatchlist);
            Assert.Equal("2022 · TV-MA · 2 seasons · 19 episodes · Drama, Mystery, Sci-Fi", TitleLogic.MetaLine(d));
            Assert.Equal("TMDB 8.4 · Rotten Tomatoes 96%", d.Ratings.Line);
            Assert.Equal("tt11280740", d.Facts.ImdbId);
        }

        [Fact]
        public async Task Children_decode_and_an_empty_answer_is_an_empty_list()
        {
            var h = new StubHandler().Json(Read("children.json")).Json("null");
            var api = Make.Api(h);
            var eps = await api.TitleChildrenAsync("s1");
            Assert.Equal("/api/v1/titles/s1/children", h.Requests[0].PathAndQuery);
            Assert.Equal(3, eps.Count);
            Assert.Equal("S01 E03  The You You Are", TitleLogic.EpisodeHeading(eps[1]));
            Assert.Equal("50m · ★ 8.5 · Ready · 40 min left", TitleLogic.EpisodeSubline(eps[1]));
            Assert.Equal("50m", TitleLogic.EpisodeSubline(eps[0]));
            Assert.Equal((eps[0].Watched ? "✓ Watched · " : "") + "♥ · You: ★★★ · 50m", TitleLogic.EpisodeState(eps[0], true, 3));
            Assert.Empty(await api.TitleChildrenAsync("s2"));
        }

        [Fact]
        public async Task Watched_flags_use_post_and_delete()
        {
            var h = new StubHandler().Empty().Empty();
            var api = Make.Api(h);
            await api.TitleSetWatchedAsync("e1", true);
            await api.TitleSetWatchedAsync("e1", false);
            Assert.Equal(HttpMethod.Post, h.Requests[0].Method);
            Assert.Equal(HttpMethod.Delete, h.Requests[1].Method);
            Assert.Equal("/api/v1/titles/e1/watched", h.Requests[1].PathAndQuery);
        }

        [Fact]
        public async Task Marks_watchlist_and_rating_calls_have_the_right_shape()
        {
            var h = new StubHandler().Json("{\"watchlist\":[\"a\"],\"favorites\":[\"e3\"],\"ratings\":{\"e1\":8}}").Empty().Empty().Empty().Empty().Empty();
            var api = Make.Api(h);
            var m = await api.TitleMarksAsync();
            Assert.Equal("e3", m.Favorites.Single());
            Assert.Equal(8, m.Ratings["e1"]);
            await api.TitleSetWatchlistAsync("t", true);
            await api.TitleSetFavoriteAsync("t", false);
            await api.TitleSetRatingAsync("t", 2);
            await api.TitleSetRatingAsync("t", null);
            await api.TitleWarmAsync("t");
            Assert.Equal(HttpMethod.Put, h.Requests[1].Method);
            Assert.Equal("/api/v1/titles/t/watchlist", h.Requests[1].PathAndQuery);
            Assert.Equal(HttpMethod.Delete, h.Requests[2].Method);
            Assert.Equal(2, (int)JObject.Parse(h.Requests[3].Body)["rating"]);
            Assert.Equal(HttpMethod.Delete, h.Requests[4].Method);
            Assert.Equal("/api/v1/titles/t/warm", h.Requests[5].PathAndQuery);
        }

        [Fact]
        public async Task Playlists_list_add_and_create()
        {
            var h = new StubHandler().Json("[{\"id\":\"p1\",\"name\":\"Weekend\",\"count\":4}]").Empty().Json("{\"id\":\"p2\",\"name\":\"New\"}");
            var api = Make.Api(h);
            var lists = await api.TitlePlaylistsAsync();
            Assert.Equal("Weekend", lists[0].Name);
            await api.TitleAddToPlaylistAsync("p1", new[] { "t1" });
            await api.TitleCreatePlaylistAsync("New", new[] { "t1" });
            Assert.Equal("/api/v1/playlists/p1/items", h.Requests[1].PathAndQuery);
            Assert.Equal("t1", (string)JObject.Parse(h.Requests[1].Body)["titleIds"][0]);
            var create = JObject.Parse(h.Requests[2].Body);
            Assert.Equal("New", (string)create["name"]);
            Assert.Equal("t1", (string)create["titleIds"][0]);
        }

        [Fact]
        public async Task Report_a_problem_lists_problems_and_sends_a_trimmed_note()
        {
            var h = new StubHandler()
                .Json("{\"items\":[{\"key\":\"audio_lang\",\"kind\":\"audio\",\"label\":\"Wrong audio language\"},{\"key\":\"other\",\"kind\":\"other\",\"label\":\"Something else\"}]}")
                .Empty().Empty().Json("{\"error\":{\"code\":\"not_found\",\"message\":\"gone\"}}", HttpStatusCode.NotFound);
            var api = Make.Api(h);
            var problems = await api.TitleIssueProblemsAsync();
            Assert.Equal(new[] { "Audio", "Something else" }, problems.Select(p => p.Heading).ToArray());
            await api.TitleReportIssueAsync("e1", "audio_lang", null);
            await api.TitleReportIssueAsync("e1", "other", "  no sound after the intro ");
            var plain = JObject.Parse(h.Requests[1].Body);
            Assert.Null(plain["message"]);
            Assert.Equal("audio_lang", (string)plain["problem"]);
            Assert.Equal("no sound after the intro", (string)JObject.Parse(h.Requests[2].Body)["message"]);
            // an older server has no list: nothing to pick from, not an error
            Assert.Empty(await api.TitleIssueProblemsAsync());
        }

        [Fact]
        public async Task Wrong_language_says_what_happened()
        {
            var h = new StubHandler().Json("{\"marked\":2,\"hidden\":true,\"request\":{\"made\":true,\"status\":\"pending\"}}")
                .Json("{\"marked\":0,\"request\":{\"made\":false,\"why\":\"Requests are off.\"}}");
            var api = Make.Api(h);
            Assert.Equal("Marked this film as the wrong language and hid it. The English version was requested and is waiting for approval.",
                (await api.TitleMarkWrongLanguageAsync("m1")).Summary("this film"));
            Assert.Equal("Nothing in season 1 was available to mark. Requests are off.", (await api.TitleMarkWrongLanguageAsync("s1")).Summary("season 1"));
            Assert.True((bool)JObject.Parse(h.Requests[0].Body)["request"]);
        }

        [Fact]
        public async Task Season_and_episode_requests_name_what_is_wanted()
        {
            var h = new StubHandler().Json("{\"id\":\"r1\",\"status\":\"pending\"}").Json("{\"id\":\"r2\",\"status\":\"approved\"}").Json("{}");
            var api = Make.Api(h);
            var a = await api.TitleCreateRequestAsync("tv", 95396, new[] { 3 });
            await api.TitleCreateRequestAsync("tv", 95396, null, new[] { new TitleEpisodeRef(1, 2) });
            await api.TitleCreateRequestAsync("movie", 603);
            Assert.Equal("pending", a.Status);
            var s = JObject.Parse(h.Requests[0].Body);
            Assert.Equal(3, (int)s["seasons"][0]);
            Assert.Null(s["episodes"]);
            var e = JObject.Parse(h.Requests[1].Body);
            Assert.Equal(1, (int)e["episodes"][0]["season"]);
            Assert.Equal(2, (int)e["episodes"][0]["episode"]);
            var movie = JObject.Parse(h.Requests[2].Body);
            Assert.Equal("movie", (string)movie["mediaType"]);
            Assert.Null(movie["seasons"]);
        }

        [Fact]
        public async Task The_missing_report_knows_what_is_requested_and_what_the_library_lacks()
        {
            var h = new StubHandler().Json(Read("missing.json"));
            var r = await Make.Api(h).TitleMissingAsync("sh1");
            Assert.Equal("/api/v1/titles/sh1/missing", h.Requests[0].PathAndQuery);
            Assert.True(r.IsRequested(3));
            Assert.False(r.IsRequested(1));
            Assert.True(r.IsEpisodeRequested(1, 2));
            Assert.False(r.IsEpisodeRequested(1, 4));
            Assert.Equal(3, r.Seasons[0].Missing.Count);
            Assert.True(r.UpcomingSeasons[0].Announced);
        }

        [Fact]
        public async Task A_tmdb_title_decodes_everything_the_page_shows()
        {
            var h = new StubHandler().Json(Read("tmdb_show.json"));
            var t = await Make.Api(h).TmdbTitleAsync("tv", 1399);
            Assert.Equal("/api/v1/tmdb/tv/1399", h.Requests[0].PathAndQuery);
            Assert.True(t.IsShow);
            Assert.Null(t.TitleId);
            Assert.Equal("2011 · TV-MA · 1h · 8 seasons · Drama, Fantasy, Action", TitleLogic.TmdbMetaLine(t, "US"));
            Assert.Equal("2011 · 16 · 1h · 8 seasons · Drama, Fantasy, Action", TitleLogic.TmdbMetaLine(t, "DE"));
            Assert.Equal("Daenerys Targaryen", t.Cast[0].Sub);
            Assert.Equal("Creator", t.Crew[0].Sub);
            Assert.Equal("Season 2", TitleLogic.SeasonName(t.Seasons[1]));
            Assert.Equal("t9", t.MoreLikeThis[0].TitleId);
            Assert.Null(t.MoreLikeThis[1].TitleId);
            var about = TitleLogic.AboutRows(t).Select(r => r.Key).ToArray();
            Assert.Equal(new[] { "Original title", "First aired", "Last aired", "Episodes", "Status", "Network", "Original language", "Country", "Keywords" }, about);
        }

        [Fact]
        public async Task My_List_puts_a_title_on_and_takes_it_off()
        {
            var h = new StubHandler().Empty().Empty().Json("{\"items\":[{\"mediaType\":\"tv\",\"tmdbId\":1399,\"title\":\"x\"}]}");
            var api = Make.Api(h);
            await api.TmdbSetWantedAsync("tv", 1399, "Game of Thrones", 2011, "https://p/x.jpg", true);
            await api.TmdbSetWantedAsync("tv", 1399, "Game of Thrones", 2011, null, false);
            Assert.Equal(HttpMethod.Put, h.Requests[0].Method);
            Assert.Equal("/api/v1/wanted/tv/1399", h.Requests[0].PathAndQuery);
            Assert.Equal("Game of Thrones", (string)JObject.Parse(h.Requests[0].Body)["title"]);
            Assert.Equal(HttpMethod.Delete, h.Requests[1].Method);
            Assert.Single(await api.TmdbWantedAsync());
        }
    }
}
