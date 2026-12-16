using System;
using System.Linq;
using System.Net.Http;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class LiveTvTests
    {
        static string Chans(string prefix, int from, int n, int total, bool withNow = true)
        {
            var items = string.Join(",", Enumerable.Range(from, n).Select(i =>
                "{\"id\":\"" + prefix + i + "\",\"number\":\"" + i + "\",\"name\":\"Chan " + i + "\",\"hd\":true,\"favourite\":false" +
                (withNow ? ",\"now\":{\"id\":\"p" + i + "\",\"start\":\"2026-12-17T09:00:00Z\",\"stop\":\"2026-12-17T10:00:00Z\",\"title\":\"News " + i + "\"}" : "") + "}"));
            return "{\"items\":[" + items + "],\"total\":" + total + ",\"offset\":" + (from - 1) + "}";
        }

        static long Ms(string iso) => LiveTime.Parse(iso).Value;

        // ---- calls ----

        [Fact]
        public async Task Channels_ask_for_a_page_with_now_and_next_and_leave_out_empty_filters()
        {
            var h = new StubHandler().Json(Chans("c", 1, 2, 2));
            var page = await Make.Api(h).LiveChannelsAsync();
            Assert.Equal("/api/v1/livetv/channels", h.Requests[0].Uri.AbsolutePath);
            Assert.Equal("?nowNext=true&offset=0&limit=60", h.Requests[0].Uri.Query);
            Assert.Equal(2, page.Items.Count);
            Assert.Equal("News 1", page.Items[0].Now.Title);
            Assert.True(page.Items[0].Hd);
        }

        [Fact]
        public async Task Channels_send_the_search_and_network_and_around_replaces_the_offset()
        {
            var h = new StubHandler().Json(Chans("c", 1, 1, 1)).Json(Chans("c", 1, 1, 1));
            var api = Make.Api(h);
            await api.LiveChannelsAsync(" bbc one ", "net1", 60, 60, false);
            Assert.Equal("?nowNext=false&q=bbc%20one&network=net1&offset=60&limit=60", h.Requests[0].Uri.Query);
            await api.LiveChannelsAsync(around: "c7", limit: 41);
            Assert.Equal("?nowNext=true&limit=41&around=c7", h.Requests[1].Uri.Query);
        }

        [Fact]
        public async Task The_guide_asks_for_the_window_and_the_channels_in_UTC()
        {
            var h = new StubHandler().Json("{\"start\":\"x\",\"end\":\"y\",\"channels\":[{\"channelId\":\"c1\",\"programmes\":[{\"id\":\"p1\",\"start\":\"2026-12-17T09:00:00Z\",\"stop\":\"2026-12-17T10:00:00Z\",\"title\":\"A\"}]}]}");
            var g = await Make.Api(h).LiveGuideAsync(DateTimeOffset.Parse("2026-12-17T08:00:00Z"), DateTimeOffset.Parse("2026-12-17T14:00:00Z"), new[] { "c1", "c2" });
            Assert.Equal("/api/v1/livetv/guide", h.Requests[0].Uri.AbsolutePath);
            Assert.Equal("?start=2026-12-17T08%3A00%3A00Z&end=2026-12-17T14%3A00%3A00Z&channelIds=c1%2Cc2", h.Requests[0].Uri.Query);
            Assert.Equal("A", g.Channels[0].Programmes[0].Title);
        }

        [Fact]
        public async Task Networks_from_an_older_server_are_an_empty_list()
        {
            var h = new StubHandler().Json("{\"error\":{\"code\":\"not_found\",\"message\":\"no\"}}", System.Net.HttpStatusCode.NotFound);
            Assert.Empty(await Make.Api(h).LiveNetworksAsync());
        }

        [Fact]
        public async Task A_favourite_is_put_or_deleted()
        {
            var h = new StubHandler().Empty().Empty();
            var api = Make.Api(h);
            await api.SetChannelFavouriteAsync("c1", true);
            await api.SetChannelFavouriteAsync("c1", false);
            Assert.Equal(HttpMethod.Put, h.Requests[0].Method);
            Assert.Equal(HttpMethod.Delete, h.Requests[1].Method);
            Assert.Equal("/api/v1/livetv/channels/c1/favourite", h.Requests[1].Uri.AbsolutePath);
        }

        // ---- playing and stopping ----

        const string PlayJson = "{\"id\":\"s9\",\"live\":true,\"channel\":{\"id\":\"c1\",\"number\":\"5\",\"name\":\"Seven\"},\"now\":{\"id\":\"p\",\"start\":\"a\",\"stop\":\"b\",\"title\":\"News\"},\"url\":\"/api/v1/livetv/hls/s9/index.m3u8\",\"hlsUrl\":\"/api/v1/livetv/hls/s9/index.m3u8\",\"mime\":\"application/vnd.apple.mpegurl\",\"method\":\"remux\",\"startMs\":0}";

        [Fact]
        public async Task Playing_a_channel_posts_the_profile_and_makes_a_player_session_of_the_answer()
        {
            var (api, t) = Transport(PlayJson);
            var s = await api.LivePlayAsync("c1", DeviceProfileBuilder.Build(new[] { "h264" }, new[] { "aac" }, 1080, false));
            Assert.Equal(HttpMethod.Post, t.Calls[0].Method);
            Assert.Equal("http://tachyon.lan:8790/api/v1/livetv/channels/c1/play", t.Calls[0].Url);
            Assert.Contains("\"profile\"", t.Calls[0].Body);
            Assert.Equal("s9", s.Id);
            Assert.Equal("5  Seven", s.Title.Title);
            Assert.True(s.IsHls);
            Assert.Equal("/api/v1/livetv/hls/s9/index.m3u8", s.PlaybackUrl);
        }

        [Fact]
        public async Task A_live_session_is_stopped_on_its_own_route_and_never_reports_progress()
        {
            var (api, t) = Transport(PlayJson);
            var s = await api.LivePlayAsync("c1", new DeviceProfile());
            await api.PlaybackProgressAsync(s.Id, 5000, false);
            Assert.Single(t.Calls); // no progress call
            await api.PlaybackStopAsync(s.Id, 5000);
            Assert.Equal("http://tachyon.lan:8790/api/v1/livetv/sessions/s9/stop", t.Calls[1].Url);
            // once stopped it is forgotten: a title's session with the same id would use the normal route
            await api.PlaybackStopAsync(s.Id, 0);
            Assert.Equal("http://tachyon.lan:8790/api/v1/sessions/s9/stop", t.Calls[2].Url);
        }

        [Fact]
        public async Task A_title_session_still_stops_on_the_title_route()
        {
            var (api, t) = Transport("{}");
            await api.PlaybackProgressAsync("t1", 1000, true);
            await api.PlaybackStopAsync("t1", 1000);
            Assert.Equal("http://tachyon.lan:8790/api/v1/sessions/t1/progress", t.Calls[0].Url);
            Assert.Equal("http://tachyon.lan:8790/api/v1/sessions/t1/stop", t.Calls[1].Url);
        }

        [Fact]
        public async Task An_answer_without_a_session_is_an_error()
        {
            var (api, _) = Transport("null");
            await Assert.ThrowsAsync<PlaybackApiException>(() => api.LivePlayAsync("c1", new DeviceProfile()));
        }

        [Fact]
        public void A_direct_method_still_plays_the_playlist()
        {
            var s = LiveLogic.ToSession(new LivePlayAnswer { Id = "x", Method = "direct", HlsUrl = "/h.m3u8", Url = "/h.m3u8", Channel = new Channel { Id = "c", Name = "N" } });
            Assert.True(s.IsHls);
        }

        static (ApiClient, Playback.FakeTransport) Transport(string answer)
        {
            var t = new Playback.FakeTransport { Answer = (m, u) => answer };
            return (new ApiClient("http://tachyon.lan:8790/") { PlaybackTransport = t }, t);
        }

        // ---- the guide's time maths ----

        [Fact]
        public void The_window_starts_an_hour_before_the_half_hour_and_lasts_six_hours()
        {
            var l = GuideLayout.Around(Ms("2026-12-17T09:40:00Z"));
            Assert.Equal(Ms("2026-12-17T08:30:00Z"), l.StartMs);
            Assert.Equal(Ms("2026-12-17T14:30:00Z"), l.EndMs);
            Assert.Equal(360 * 6, l.TotalWidth);
        }

        [Fact]
        public void A_programme_is_clipped_to_the_window_and_flags_which_edge()
        {
            var l = new GuideLayout(Ms("2026-12-17T09:00:00Z"), Ms("2026-12-17T12:00:00Z"), 6, 48);
            var cell = l.Cell(new Programme { Start = "2026-12-17T08:00:00Z", Stop = "2026-12-17T10:00:00Z", Title = "A" });
            Assert.Equal(0, cell.X);
            Assert.Equal(60 * 6 - GuideLayout.Gap, cell.Width);
            Assert.True(cell.StartsBefore);
            Assert.False(cell.EndsAfter);
            Assert.Null(l.Cell(new Programme { Start = "2026-12-17T12:00:00Z", Stop = "2026-12-17T13:00:00Z" }));
            Assert.Null(l.Cell(new Programme { Start = "2026-12-17T07:00:00Z", Stop = "2026-12-17T09:00:00Z" }));
            Assert.Null(l.Cell(new Programme { Start = "nonsense", Stop = "2026-12-17T10:00:00Z" }));
        }

        [Fact]
        public void A_short_programme_is_never_narrower_than_the_minimum_so_it_can_be_focused()
        {
            var l = new GuideLayout(Ms("2026-12-17T09:00:00Z"), Ms("2026-12-17T12:00:00Z"), 6, 48);
            var cell = l.Cell(new Programme { Start = "2026-12-17T09:30:00Z", Stop = "2026-12-17T09:32:00Z" });
            Assert.Equal(48 - GuideLayout.Gap, cell.Width);
        }

        [Fact]
        public void Cells_come_in_time_order_and_ticks_sit_on_the_half_hour()
        {
            var l = new GuideLayout(Ms("2026-12-17T09:15:00Z"), Ms("2026-12-17T11:00:00Z"), 6, 48);
            var cells = l.Cells(new[]
            {
                new Programme { Start = "2026-12-17T10:00:00Z", Stop = "2026-12-17T11:00:00Z", Title = "B" },
                new Programme { Start = "2026-12-17T09:00:00Z", Stop = "2026-12-17T10:00:00Z", Title = "A" },
            });
            Assert.Equal(new[] { "A", "B" }, cells.Select(c => c.Programme.Title).ToArray());
            var ticks = l.Ticks();
            Assert.Equal(new[] { Ms("2026-12-17T09:30:00Z"), Ms("2026-12-17T10:00:00Z"), Ms("2026-12-17T10:30:00Z") }, ticks.Select(t => t.Key).ToArray());
            Assert.Equal(15 * 6, ticks[0].Value);
        }

        [Fact]
        public void The_now_line_exists_only_inside_the_window()
        {
            var l = new GuideLayout(Ms("2026-12-17T09:00:00Z"), Ms("2026-12-17T12:00:00Z"));
            Assert.Equal(30 * 6, l.NowX(Ms("2026-12-17T09:30:00Z")));
            Assert.Null(l.NowX(Ms("2026-12-17T12:00:00Z")));
            Assert.Null(l.NowX(Ms("2026-12-17T08:00:00Z")));
        }

        [Fact]
        public void Progress_and_airing_follow_the_clock()
        {
            var p = new Programme { Start = "2026-12-17T09:00:00Z", Stop = "2026-12-17T10:00:00Z" };
            Assert.Equal(0.5, LiveTime.Progress(p, Ms("2026-12-17T09:30:00Z")));
            Assert.Equal(0, LiveTime.Progress(p, Ms("2026-12-17T08:00:00Z")));
            Assert.Equal(1, LiveTime.Progress(p, Ms("2026-12-17T11:00:00Z")));
            Assert.True(LiveTime.Airing(p, Ms("2026-12-17T09:59:59Z")));
            Assert.False(LiveTime.Airing(p, Ms("2026-12-17T10:00:00Z")));
            Assert.Equal("2026-12-17T09:00:00Z", LiveTime.Format(Ms("2026-12-17T09:00:00Z")));
        }

        [Fact]
        public void A_channel_label_has_its_number_and_the_detail_line_skips_what_is_missing()
        {
            Assert.Equal("5  Seven", LiveLogic.ChannelLabel(new Channel { Number = "5", Name = "Seven" }));
            Assert.Equal("Seven", LiveLogic.ChannelLabel(new Channel { Name = "Seven" }));
            Assert.Equal("HD  ·  Brazil", LiveLogic.ChannelDetail(new Channel { Hd = true, Region = "Brazil" }));
            Assert.Equal("", LiveLogic.ChannelDetail(new Channel()));
        }

        // ---- the channel list ----

        [Fact]
        public async Task The_list_pages_to_the_total_skips_repeats_and_then_stops_asking()
        {
            var h = new StubHandler().Json("{\"items\":[]}").Json(Chans("c", 1, 60, 70)).Json(Chans("c", 56, 15, 70));
            var vm = new LiveChannelsVm(Make.Api(h));
            await vm.StartAsync();
            Assert.Equal(60, vm.Items.Count);
            Assert.True(vm.HasMore);
            Assert.True(vm.NeedsMore(55));
            Assert.False(vm.NeedsMore(10));
            await vm.LoadMoreAsync();
            Assert.Equal(70, vm.Items.Count); // 5 repeats dropped
            Assert.Equal(70, vm.Items.Select(c => c.Id).Distinct().Count());
            Assert.False(vm.HasMore);
            var asked = h.Requests.Count;
            await vm.LoadMoreAsync();
            Assert.Equal(asked, h.Requests.Count);
            Assert.Contains("offset=60", h.Requests.Last().Uri.Query);
        }

        [Fact]
        public async Task Searching_starts_again_from_the_first_page_with_the_words()
        {
            var h = new StubHandler().Json("{\"items\":[]}").Json(Chans("c", 1, 3, 3)).Json(Chans("d", 1, 1, 1));
            var vm = new LiveChannelsVm(Make.Api(h));
            await vm.StartAsync();
            await vm.SetQueryAsync("news");
            Assert.Single(vm.Items);
            Assert.Equal("d1", vm.Items[0].Id);
            Assert.Contains("q=news", h.Requests.Last().Uri.Query);
            Assert.Contains("offset=0", h.Requests.Last().Uri.Query);
        }

        [Fact]
        public async Task A_failed_load_says_so_in_plain_words_and_try_again_works()
        {
            var h = new StubHandler().Json("{\"items\":[]}").Throw(new HttpRequestException("down")).Json(Chans("c", 1, 2, 2));
            var vm = new LiveChannelsVm(Make.Api(h));
            await vm.StartAsync();
            Assert.NotNull(vm.Error);
            Assert.Empty(vm.Items);
            await vm.ReloadAsync();
            Assert.Null(vm.Error);
            Assert.Equal(2, vm.Items.Count);
        }

        [Fact]
        public async Task Refreshing_updates_now_and_next_in_place_and_a_failed_refresh_changes_nothing()
        {
            var fresh = Chans("c", 1, 2, 2).Replace("News 1", "Weather");
            var h = new StubHandler().Json("{\"items\":[]}").Json(Chans("c", 1, 2, 2)).Json(fresh).Throw(new HttpRequestException("down"));
            var vm = new LiveChannelsVm(Make.Api(h));
            await vm.StartAsync();
            var first = vm.Items[0];
            var tells = 0;
            vm.ChannelsUpdated += () => tells++;
            await vm.RefreshAsync();
            Assert.Same(first, vm.Items[0]);
            Assert.Equal("Weather", first.Now.Title);
            Assert.Equal(1, tells);
            await vm.RefreshAsync();
            Assert.Equal("Weather", first.Now.Title);
            Assert.Null(vm.Error);
        }

        [Fact]
        public async Task A_favourite_flips_only_when_the_server_took_it()
        {
            var h = new StubHandler().Json("{\"items\":[]}").Json(Chans("c", 1, 1, 1)).Empty().Throw(new HttpRequestException("down"));
            var vm = new LiveChannelsVm(Make.Api(h));
            await vm.StartAsync();
            var c = vm.Items[0];
            await vm.ToggleFavouriteAsync(c);
            Assert.True(c.Favourite);
            Assert.Null(vm.Notice);
            await vm.ToggleFavouriteAsync(c);
            Assert.True(c.Favourite);
            Assert.NotNull(vm.Notice);
        }

        // ---- the guide ----

        static string GuideFor(string prefix, int from, int n)
        {
            var chans = string.Join(",", Enumerable.Range(from, n).Select(i =>
                "{\"channelId\":\"" + prefix + i + "\",\"programmes\":[{\"id\":\"p" + i + "\",\"start\":\"2026-12-17T09:00:00Z\",\"stop\":\"2026-12-17T10:00:00Z\",\"title\":\"Show " + i + "\"}]}"));
            return "{\"channels\":[" + chans + "]}";
        }

        [Fact]
        public async Task The_guide_rows_arrive_with_their_programmes_and_more_follow_at_the_end()
        {
            var h = new StubHandler().Json(Chans("c", 1, 60, 62, false)).Json(GuideFor("c", 1, 60)).Json(Chans("c", 61, 2, 62, false)).Json(GuideFor("c", 61, 2));
            var vm = new LiveGuideVm(Make.Api(h), () => Ms("2026-12-17T09:40:00Z"));
            await vm.RefreshAsync();
            Assert.Equal(60, vm.Channels.Count);
            Assert.Equal("Show 3", vm.CellsFor("c3")[0].Programme.Title);
            Assert.Equal(Ms("2026-12-17T08:30:00Z"), vm.Layout.StartMs);
            Assert.Contains("nowNext=false", h.Requests[0].Uri.Query);
            Assert.Contains("channelIds=c1%2Cc2", h.Requests[1].Uri.Query);
            Assert.True(vm.NeedsMore(55));
            await vm.LoadMoreAsync();
            Assert.Equal(62, vm.Channels.Count);
            Assert.Single(vm.CellsFor("c62"));
            Assert.Empty(vm.CellsFor("nobody"));
            Assert.False(vm.HasMore);
        }

        [Fact]
        public async Task A_channel_the_guide_has_nothing_for_still_gets_an_empty_row()
        {
            var h = new StubHandler().Json(Chans("c", 1, 2, 2, false)).Json(GuideFor("c", 1, 1));
            var vm = new LiveGuideVm(Make.Api(h), () => Ms("2026-12-17T09:40:00Z"));
            await vm.RefreshAsync();
            Assert.Equal(2, vm.Channels.Count);
            Assert.Empty(vm.CellsFor("c2"));
        }

        [Fact]
        public async Task A_guide_that_cannot_load_says_so_and_nothing_is_left_half_shown()
        {
            var h = new StubHandler().Json(Chans("c", 1, 2, 2, false)).Throw(new HttpRequestException("down"));
            var vm = new LiveGuideVm(Make.Api(h));
            await vm.RefreshAsync();
            Assert.NotNull(vm.Error);
            Assert.Empty(vm.Channels);
        }
    }
}
