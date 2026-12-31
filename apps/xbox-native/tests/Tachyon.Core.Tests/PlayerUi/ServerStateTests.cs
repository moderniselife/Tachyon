using System;
using System.Net.Http;
using System.Threading.Tasks;
using Tachyon.Core.PlayerUi;
using Tachyon.Core.Tests.Playback;
using Xunit;

namespace Tachyon.Core.Tests.PlayerUi
{
    public class ServerStateTests
    {
        static ApiClient Api(Func<HttpMethod, string, string> answer, out FakeTransport t)
        {
            t = new FakeTransport { Answer = answer };
            return new ApiClient("http://h") { PlaybackTransport = t };
        }

        [Fact]
        public void A_proxy_502_503_504_is_down_any_other_answer_is_up()
        {
            foreach (var c in new[] { 502, 503, 504 }) Assert.Equal(ServerState.Down, ServerProbe.Classify(new PlaybackApiException(c, "x", "x")));
            foreach (var c in new[] { 401, 404, 500 }) Assert.Equal(ServerState.Up, ServerProbe.Classify(new PlaybackApiException(c, "x", "x")));
        }

        [Fact]
        public void A_timeout_is_slow_and_a_refused_connection_is_down()
        {
            Assert.Equal(ServerState.Slow, ServerProbe.Classify(new TimeoutException("slow")));
            Assert.Equal(ServerState.Down, ServerProbe.Classify(new HttpRequestException("refused")));
        }

        [Fact]
        public async Task A_timeout_is_never_a_restart_and_is_asked_once()
        {
            var api = Api((m, u) => throw new TimeoutException("slow"), out var t);
            Assert.Equal(ServerState.Slow, await api.PlayerServerStateAsync(default(System.Threading.CancellationToken), TimeSpan.Zero));
            Assert.Single(t.Calls);
        }

        [Fact]
        public async Task Down_needs_two_looks_in_a_row()
        {
            var api = Api((m, u) => throw new HttpRequestException("refused"), out var t);
            Assert.Equal(ServerState.Down, await api.PlayerServerStateAsync(default(System.Threading.CancellationToken), TimeSpan.Zero));
            Assert.Equal(2, t.Calls.Count);

            var n = 0;
            var once = Api((m, u) => ++n == 1 ? throw new PlaybackApiException(503, "x", "x") : "{}", out var t2);
            Assert.Equal(ServerState.Up, await once.PlayerServerStateAsync(default(System.Threading.CancellationToken), TimeSpan.Zero));
        }
    }
}
