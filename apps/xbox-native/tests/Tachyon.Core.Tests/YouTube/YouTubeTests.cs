using System.Linq;
using System.Net;
using System.Threading.Tasks;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class YouTubeTests
    {
        const string Home = @"{""continue"":[{""id"":""v1"",""title"":""Half watched"",""duration"":600,""positionS"":150}],
            ""subscriptions"":{""items"":[{""id"":""v2"",""title"":""Sub"",""channel"":""Chan"",""channelId"":""UC1"",""viewCount"":1234,""thumbnail"":""https://i.ytimg.com/vi/v2/hq.jpg""}]},
            ""recommended"":{""items"":[],""error"":""YouTube asked us to sign in""},""account"":""profile""}";

        static PathStub Server() => new PathStub()
            .On("GET", "/youtube/status", @"{""enabled"":true,""available"":true,""signedIn"":true,""account"":""profile""}")
            .On("GET", "/youtube/home", Home)
            .On("GET", "/youtube/search", @"{""items"":[{""id"":""s1"",""title"":""Found""}]}")
            .On("GET", "/youtube/feed/watch-later", @"{""items"":[{""id"":""w1"",""title"":""Later"",""live"":true}]}")
            .On("GET", "/youtube/channel/UC1", @"{""channel"":{""id"":""UC1"",""name"":""Chan"",""avatar"":""https://yt3.example/a.jpg""},""items"":[{""id"":""c1"",""title"":""Vid""}]}")
            .On("POST", "/youtube/videos/v2/play", @"{""id"":""sess1"",""hlsUrl"":""/api/v1/youtube/sessions/sess1/index.m3u8"",""live"":false,""startMs"":0,""durationMs"":600000,""video"":{""id"":""v2"",""title"":""Sub"",""channel"":""Chan""}}")
            .On("POST", "/youtube/videos/v2/progress", "{}")
            .On("POST", "/youtube/sessions/sess1/stop", "{}");

        [Fact]
        public void Lengths_views_and_ages_read_like_youtube()
        {
            Assert.Equal("3:07", YouTubeFormat.Duration(187));
            Assert.Equal("1:02:03", YouTubeFormat.Duration(3723));
            Assert.Null(YouTubeFormat.Duration(0));
            Assert.Null(YouTubeFormat.Duration(null));
            Assert.Equal("1 view", YouTubeFormat.Views(1));
            Assert.Equal("950 views", YouTubeFormat.Views(950));
            Assert.Equal("1.2K views", YouTubeFormat.Views(1234));
            Assert.Equal("34M views", YouTubeFormat.Views(34000000));
            Assert.Equal("2.5B views", YouTubeFormat.Views(2500000000));
            Assert.Null(YouTubeFormat.Views(null));
            const long now = 10_000_000_000_000;
            Assert.Equal("1 minute ago", YouTubeFormat.Ago(now / 1000 - 5, now));
            Assert.Equal("3 hours ago", YouTubeFormat.Ago(now / 1000 - 3 * 3600, now));
            Assert.Equal("2 days ago", YouTubeFormat.Ago(now / 1000 - 2 * 86400, now));
            Assert.Equal("2 months ago", YouTubeFormat.Ago(now / 1000 - 65 * 86400, now));
            Assert.Equal("1 year ago", YouTubeFormat.Ago(now / 1000 - 400 * 86400, now));
        }

        [Fact]
        public void A_card_knows_its_picture_badge_line_and_how_far_you_got()
        {
            var home = TachyonJson.Deserialize<YouTubeHome>(Home);
            var half = home.Continue[0];
            Assert.Equal(0.25, half.Progress);
            Assert.Equal("10:00", YouTubeFormat.Badge(half));
            Assert.Equal("https://i.ytimg.com/vi/v1/mqdefault.jpg", half.Thumb);
            var sub = home.Subscriptions.Items[0];
            Assert.Equal("https://i.ytimg.com/vi/v2/hq.jpg", sub.Thumb);
            Assert.Equal("Chan · 1.2K views", YouTubeFormat.Meta(sub, 0));
            Assert.Equal("YouTube asked us to sign in", home.Recommended.Error);
            Assert.Equal(1.0, new YouTubeItem { Finished = true }.Progress);
            Assert.Equal("LIVE", YouTubeFormat.Badge(new YouTubeItem { Live = true, Duration = 5 }));
        }

        [Fact]
        public async Task Home_loads_after_asking_whether_youtube_works()
        {
            var h = Server();
            var vm = new YouTubeVm(h.Api());
            await vm.StartAsync();
            Assert.True(vm.ShowingHome);
            Assert.True(vm.HasFeeds);
            Assert.Equal("v1", vm.Home.Continue[0].Id);
            Assert.False(vm.Loading);
            Assert.Null(vm.Unavailable);
        }

        [Fact]
        public async Task Search_and_feeds_replace_each_other_and_home_comes_back()
        {
            var h = Server();
            var vm = new YouTubeVm(h.Api());
            await vm.StartAsync();
            await vm.SearchAsync("  cats ");
            Assert.False(vm.ShowingHome);
            Assert.Equal("cats", vm.Query);
            Assert.Equal("s1", vm.List[0].Id);
            Assert.Equal("cats", System.Uri.UnescapeDataString(h.To("GET", "/youtube/search").Single().Uri.Query.Split('&').First(p => p.Contains("q=")).Replace("?q=", "").Replace("q=", "")));
            await vm.ShowAsync(YouTubeFeed.WatchLater);
            Assert.Equal("", vm.Query);
            Assert.True(vm.List[0].Live);
            await vm.ShowAsync(null);
            Assert.True(vm.ShowingHome);
        }

        [Fact]
        public async Task When_youtube_is_not_available_nothing_else_is_asked()
        {
            var h = new PathStub().On("GET", "/youtube/status", @"{""enabled"":true,""available"":false,""needsSignIn"":true}");
            var vm = new YouTubeVm(h.Api());
            await vm.StartAsync();
            Assert.Contains("Sign in to YouTube", vm.Unavailable);
            Assert.All(h.Requests, r => Assert.Equal("/api/v1/youtube/status", r.Uri.AbsolutePath));
            var restricted = new PathStub().On("GET", "/youtube/status", @"{""enabled"":true,""restricted"":true}");
            var r2 = new YouTubeVm(restricted.Api());
            await r2.StartAsync();
            Assert.Equal("YouTube isn't available on this profile.", r2.Unavailable);
            Assert.False(r2.Status.Visible);
        }

        [Fact]
        public async Task A_failed_search_says_so()
        {
            var h = new PathStub()
                .On("GET", "/youtube/status", @"{""enabled"":true,""available"":true}")
                .On("GET", "/youtube/home", "{}")
                .On("GET", "/youtube/search", s => (HttpStatusCode.BadGateway, @"{""error"":{""code"":""x"",""message"":""YouTube did not answer.""}}"));
            var vm = new YouTubeVm(h.Api());
            await vm.StartAsync();
            await vm.SearchAsync("x");
            Assert.Equal("YouTube did not answer.", vm.Error);
            Assert.False(vm.Loading);
        }

        [Fact]
        public async Task A_channel_loads_with_its_name()
        {
            var vm = new YouTubeChannelVm(Server().Api(), "UC1");
            await vm.StartAsync();
            Assert.Equal("Chan", vm.Name);
            Assert.Equal("c1", vm.Page.Items[0].Id);
        }

        [Fact]
        public async Task Playing_posts_the_choices_and_progress_goes_with_the_length()
        {
            var h = Server();
            var api = h.Api();
            var play = await api.YouTubePlayAsync("v2", restart: false, startS: 42.5);
            Assert.Equal("sess1", play.Id);
            Assert.Equal("/api/v1/youtube/sessions/sess1/index.m3u8", play.HlsUrl);
            var body = Newtonsoft.Json.Linq.JObject.Parse(h.To("POST", "/youtube/videos/v2/play").Single().Body);
            Assert.False((bool)body["restart"]);
            Assert.Equal(42.5, (double)body["startS"]);
            Assert.Null(body["maxHeight"]);
            await api.YouTubeProgressAsync("v2", 30, 600);
            var prog = Newtonsoft.Json.Linq.JObject.Parse(h.To("POST", "/youtube/videos/v2/progress").Single().Body);
            Assert.Equal(30.0, (double)prog["positionS"]);
            Assert.Equal(600.0, (double)prog["durationS"]);
            await api.YouTubeStopAsync("sess1");
            Assert.Single(h.To("POST", "/youtube/sessions/sess1/stop"));
        }

        [Fact]
        public void The_video_screen_reports_every_fifteen_seconds_but_never_for_live()
        {
            Assert.False(YouTubePlayback.ReportDue(14000, 0, true, false));
            Assert.True(YouTubePlayback.ReportDue(15000, 0, true, false));
            Assert.False(YouTubePlayback.ReportDue(60000, 0, true, true));
            Assert.False(YouTubePlayback.ReportDue(60000, 0, false, false));
            Assert.Equal("abc", YouTubePlayback.VideoId(" abc "));
            Assert.Null(YouTubePlayback.VideoId(null));
            Assert.Null(YouTubePlayback.VideoId(5));
        }

        [Fact]
        public void The_player_sees_a_video_as_its_title_with_the_channel_under_it()
        {
            var item = Tachyon.Core.PlayerUi.PlayerSources.YouTubeItem(new YouTubePlay { DurationMs = 90000, Video = new YouTubeVideo { Id = "abc", Title = "A film", Channel = "Some channel" } });
            Assert.Equal("abc", item.Id);
            Assert.Equal("youtube", item.Kind);
            Assert.Equal("A film", Tachyon.Core.PlayerUi.PlayerHeading.Heading(item));
            Assert.Null(Tachyon.Core.PlayerUi.PlayerHeading.Subheading(item));   // not an episode
            Assert.Equal("Some channel", Tachyon.Core.PlayerUi.PlayerSources.Subheading(item, null, 0));
            Assert.Equal(90000, item.DurationMs);
        }
    }
}
