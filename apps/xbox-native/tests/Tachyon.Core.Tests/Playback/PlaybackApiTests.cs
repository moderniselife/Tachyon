using System;
using System.Collections.Generic;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;
using Tachyon.Core;
using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    class FakeTransport : IPlaybackTransport
    {
        public readonly List<(HttpMethod Method, string Url, string Body)> Calls = new List<(HttpMethod, string, string)>();
        public Func<HttpMethod, string, string> Answer = (m, u) => "{}";

        public Task<string> SendAsync(HttpMethod method, string url, string jsonBody, TimeSpan timeout, CancellationToken ct)
        {
            Calls.Add((method, url, jsonBody));
            try { return Task.FromResult(Answer(method, url)); }
            catch (Exception e) { return Task.FromException<string>(e); }
        }
    }

    public class PlaybackApiTests
    {
        static (ApiClient, FakeTransport) Make(string answer = "{}")
        {
            var t = new FakeTransport { Answer = (m, u) => answer };
            return (new ApiClient("http://tachyon.lan:8790/") { PlaybackTransport = t }, t);
        }

        [Fact]
        public async Task PlayPostsTheProfileAndReadsTheSession()
        {
            var (api, t) = Make(PlaybackFixtures.PlayExtrasJson);
            var profile = DeviceProfileBuilder.Build(new[] { "hevc" }, new[] { "ac3" }, 2160, true);
            var s = await api.PlayAsync("e2", profile, audioIndex: 2, startMs: 5000, fileId: "103");
            Assert.Equal("s2", s.Id);
            Assert.Equal(HttpMethod.Post, t.Calls[0].Method);
            Assert.Equal("http://tachyon.lan:8790/api/v1/titles/e2/play", t.Calls[0].Url);
            var body = JObject.Parse(t.Calls[0].Body);
            Assert.Equal(2, (int)body["audioIndex"]);
            Assert.Equal("103", (string)body["fileId"]);
            Assert.Equal(2160, (int)body["profile"]["maxHeight"]);
            Assert.True((bool)body["profile"]["hdr"]);
            Assert.Null(body["subtitleIndex"]);
            Assert.DoesNotContain("pgs", body["profile"]["subtitles"].ToString());
            Assert.True((bool)body["profile"]["hardwareH264Only"]);
        }

        [Fact]
        public async Task ProgressAndStopGoToTheSession()
        {
            var (api, t) = Make();
            await api.PlaybackProgressAsync("s2", 61_500, true);
            await api.PlaybackStopAsync("s2", -5);
            Assert.Equal("http://tachyon.lan:8790/api/v1/sessions/s2/progress", t.Calls[0].Url);
            Assert.Equal(61_500, (long)JObject.Parse(t.Calls[0].Body)["positionMs"]);
            Assert.True((bool)JObject.Parse(t.Calls[0].Body)["paused"]);
            Assert.Equal("http://tachyon.lan:8790/api/v1/sessions/s2/stop", t.Calls[1].Url);
            Assert.Equal(0, (long)JObject.Parse(t.Calls[1].Body)["positionMs"]);
        }

        [Fact]
        public async Task NextEpisodeCanBeNull()
        {
            var (api, _) = Make("null");
            Assert.Null(await api.NextEpisodeAsync("t"));
            var (api2, _) = Make("{\"id\":\"e3\",\"title\":\"Third\",\"code\":\"S01 E03\"}");
            Assert.Equal("e3", (await api2.NextEpisodeAsync("t")).Id);
        }

        [Fact]
        public async Task TrickplayNotMadeYetIsNull()
        {
            var t = new FakeTransport { Answer = (m, u) => throw new PlaybackApiException(404, "not_found", "No thumbnails yet.") };
            var api = new ApiClient("http://h") { PlaybackTransport = t };
            Assert.Null(await api.TrickplayAsync("e2"));
        }

        [Fact]
        public async Task SubtitleSearchAndDownload()
        {
            var (api, t) = Make("{\"items\":[{\"osFileId\":1955012345,\"language\":\"en\",\"release\":\"R\",\"downloads\":12400,\"trusted\":true,\"fps\":23.976},{\"osFileId\":2,\"language\":\"en\",\"fps\":null}]}");
            var hits = await api.SearchSubtitlesAsync("m1", "en,fr");
            Assert.Equal(2, hits.Count);
            Assert.Equal(1955012345L, hits[0].OsFileId);
            Assert.True(hits[0].Trusted);
            Assert.Null(hits[1].Fps);
            Assert.Equal("http://tachyon.lan:8790/api/v1/titles/m1/subtitles/search?lang=en%2Cfr", t.Calls[0].Url);

            var (api2, t2) = Make("{\"saved\":true,\"remaining\":18,\"resetTime\":\"2026-12-10T00:00:00.000Z\"}");
            var r = await api2.DownloadSubtitleAsync("m1", 1955012345, "en", "103");
            Assert.Equal(18, r.Remaining);
            Assert.Equal(1955012345L, (long)JObject.Parse(t2.Calls[0].Body)["osFileId"]);
            Assert.Equal("103", (string)JObject.Parse(t2.Calls[0].Body)["fileId"]);
        }

        [Fact]
        public async Task SearchWithoutOpenSubtitlesIsEmpty()
        {
            var t = new FakeTransport { Answer = (m, u) => throw new PlaybackApiException(404, "not_found", "x") };
            var api = new ApiClient("http://h") { PlaybackTransport = t };
            Assert.Empty(await api.SearchSubtitlesAsync("m1", "en"));
        }

        [Fact]
        public async Task QueuesStepThroughTheList()
        {
            var (api, t) = Make("{\"index\":1,\"count\":2,\"item\":{\"id\":\"e2\",\"title\":\"Second\"}}");
            var step = await api.QueueNextAsync("q1");
            Assert.Equal("e2", step.Item.Id);
            Assert.Equal("http://tachyon.lan:8790/api/v1/queues/q1/next", t.Calls[0].Url);
            var (api2, _) = Make("{\"index\":1,\"count\":2,\"item\":null}");
            Assert.Null((await api2.QueueNextAsync("q1")).Item);
        }

        [Fact]
        public void ErrorsKeepTheServersPlainMessage()
        {
            var e = PlaybackApiException.From(503, "Service Unavailable", "{\"error\":{\"code\":\"quota\",\"message\":\"Today's subtitle downloads are used up.\"}}");
            Assert.Equal(503, e.Status);
            Assert.Equal("quota", e.Code);
            Assert.Equal("Today's subtitle downloads are used up.", e.Message);
            Assert.Equal("Bad Gateway", PlaybackApiException.From(502, "Bad Gateway", "<html>").Message);
        }
    }
}
