using System.Net;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    /// <summary>Playback calls use the base client's sign-in: nothing is set after sign-in or a profile switch.</summary>
    public class PlaybackAuthTests
    {
        [Fact]
        public async Task Playback_calls_carry_the_sessions_token_and_profile()
        {
            var h = new StubHandler().Empty();
            var api = Make.Api(h, token: "tok.p2", profile: "p2");
            await api.PlaybackProgressAsync("s2", 1000, false);
            var sent = h.Requests[0];
            Assert.Equal("Bearer tok.p2", sent.Request.Headers.Authorization.ToString());
            Assert.Equal("p2", sent.Header("X-Tachyon-Profile"));
            Assert.Equal("120", sent.Header("X-Tachyon-Tz-Offset"));
            Assert.Equal("Xbox", sent.Header("X-Tachyon-Client")); // or Now Playing says "Unknown"
            Assert.Equal("http://srv:8790/api/v1/sessions/s2/progress", sent.Uri.ToString());
        }

        [Fact]
        public async Task A_profile_switch_applies_to_the_next_playback_call_without_setting_anything()
        {
            var h = new StubHandler().Empty().Empty();
            var conn = new Conn("http://srv:8790", "tok.p1", "p1");
            var api = new ApiClient(() => conn, h);
            await api.PlaybackProgressAsync("s", 1, false);
            conn = new Conn("http://srv:8790", "tok.p2", "p2");
            await api.PlaybackProgressAsync("s", 2, false);
            Assert.Equal("Bearer tok.p1", h.Requests[0].Request.Headers.Authorization.ToString());
            Assert.Equal("Bearer tok.p2", h.Requests[1].Request.Headers.Authorization.ToString());
            Assert.Equal("p2", h.Requests[1].Header("X-Tachyon-Profile"));
            Assert.Equal("tok.p2", api.PlaybackToken); // media addresses get ?token= from the same place
        }

        [Fact]
        public async Task An_explicit_token_still_wins()
        {
            var h = new StubHandler().Empty();
            var api = Make.Api(h);
            api.PlaybackToken = "other";
            await api.PlaybackProgressAsync("s", 1, false);
            Assert.Equal("Bearer other", h.Requests[0].Request.Headers.Authorization.ToString());
        }

        [Fact]
        public async Task A_401_during_playback_ends_the_session_like_any_other_call()
        {
            var h = new StubHandler().Json("{\"error\":{\"code\":\"unauthorized\",\"message\":\"Sign in again.\"}}", HttpStatusCode.Unauthorized);
            var api = Make.Api(h);
            var raised = 0;
            api.Unauthorized += () => raised++;
            var e = await Assert.ThrowsAsync<PlaybackApiException>(() => api.PlaybackProgressAsync("s", 1, false));
            Assert.Equal(401, e.Status);
            Assert.Equal(1, raised);
        }
    }
}
