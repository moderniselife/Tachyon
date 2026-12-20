using System;
using System.Net;
using System.Net.Http;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class ApiClientTests
    {
        [Fact]
        public void Url_joins_the_server_and_the_api_route()
        {
            var api = new ApiClient("http://tachyon.local:8080/");
            Assert.Equal("http://tachyon.local:8080/api/v1/titles", api.Url("/titles"));
        }

        [Fact]
        public void A_blank_server_address_is_refused()
        {
            Assert.Throws<ArgumentException>(() => new ApiClient("  "));
        }

        [Fact]
        public async Task Sends_bearer_profile_timezone_and_accept_headers()
        {
            var h = new StubHandler().Json(Fixture.Read("status.json"));
            var status = await Make.Api(h).StatusAsync();
            var r = h.Requests[0];
            Assert.Equal("/api/v1/status", r.PathAndQuery);
            Assert.Equal(HttpMethod.Get, r.Method);
            Assert.Equal("Bearer tok", r.Request.Headers.Authorization.ToString());
            Assert.Equal("p2", r.Header("X-Tachyon-Profile"));
            Assert.Equal("120", r.Header("X-Tachyon-Tz-Offset"));
            Assert.Contains("application/json", r.Header("Accept"));
            Assert.Equal(42, status.Sources[0].LatencyMs);
        }

        [Fact]
        public async Task The_timezone_header_is_sent_even_when_signed_out()
        {
            var h = new StubHandler().Json("{\"needed\":true}");
            // default offset: whatever this machine's is, but always present and a whole number
            var real = new ApiClient(() => new Conn("http://srv:8790"), h);
            await real.SetupNeededAsync();
            Assert.True(int.TryParse(h.Requests[0].Header("X-Tachyon-Tz-Offset"), out _));
            Assert.Null(h.Requests[0].Request.Headers.Authorization);
            Assert.Null(h.Requests[0].Header("X-Tachyon-Profile"));
        }

        [Fact]
        public async Task Uses_the_connection_as_it_is_at_the_time_of_each_call()
        {
            var h = new StubHandler().Json("{}").Json("{}");
            var c = new Conn("http://one:1", "a", null);
            var api = new ApiClient(() => c, h);
            await api.StatusAsync();
            c = new Conn("http://two:2", "b", "p9");
            await api.StatusAsync();
            Assert.Equal("one", h.Requests[0].Uri.Host);
            Assert.Equal("two", h.Requests[1].Uri.Host);
            Assert.Equal("Bearer b", h.Requests[1].Request.Headers.Authorization.ToString());
        }

        [Fact]
        public async Task Error_envelope_becomes_an_ApiException_with_the_servers_words()
        {
            var h = new StubHandler().Json(Fixture.Read("error.json"), HttpStatusCode.NotFound);
            var e = await Assert.ThrowsAsync<ApiException>(() => Make.Api(h).StatusAsync());
            Assert.Equal(404, e.Status);
            Assert.Equal("not_found", e.Code);
            Assert.Equal("no such title", e.Message);
        }

        [Fact]
        public async Task An_error_without_a_body_gets_a_plain_message()
        {
            var h = new StubHandler().Empty(HttpStatusCode.BadGateway).Json("<html>bad gateway</html>", HttpStatusCode.ServiceUnavailable);
            var api = Make.Api(h);
            var a = await Assert.ThrowsAsync<ApiException>(() => api.StatusAsync());
            Assert.Equal("http_502", a.Code);
            Assert.Contains("restarting", a.Message);
            var b = await Assert.ThrowsAsync<ApiException>(() => api.StatusAsync());
            Assert.Equal(503, b.Status);
            Assert.DoesNotContain("<html>", b.Message);
        }

        [Fact]
        public async Task Choices_come_from_error_data()
        {
            var h = new StubHandler().Json("{\"error\":{\"code\":\"choose_profile\",\"message\":\"Pick one\",\"data\":{\"profiles\":[\"Joe\",\"Kid\"]}}}", HttpStatusCode.Conflict);
            var e = await Assert.ThrowsAsync<ApiException>(() => Make.Api(h).MeAsync());
            Assert.Equal(new[] { "Joe", "Kid" }, e.Choices);
        }

        [Fact]
        public async Task A_401_on_a_normal_route_raises_Unauthorized()
        {
            var h = new StubHandler().Json("{\"error\":{\"code\":\"unauthorized\",\"message\":\"bad token\"}}", HttpStatusCode.Unauthorized);
            var api = Make.Api(h);
            var raised = 0;
            api.Unauthorized += () => raised++;
            var e = await Assert.ThrowsAsync<ApiException>(() => api.StatusAsync());
            Assert.True(e.IsUnauthorized);
            Assert.Equal(1, raised);
        }

        [Fact]
        public async Task A_failed_login_does_not_sign_out()
        {
            var h = new StubHandler().Json("{\"error\":{\"code\":\"bad_credentials\",\"message\":\"nope\"}}", HttpStatusCode.Unauthorized);
            var api = Make.Api(h);
            var raised = 0;
            api.Unauthorized += () => raised++;
            var e = await Assert.ThrowsAsync<ApiException>(() => api.LoginAsync("a", "b"));
            Assert.Equal("bad_credentials", e.Code);
            Assert.Equal(0, raised);
        }

        [Fact]
        public async Task A_slow_play_call_gets_longer_than_an_ordinary_one()
        {
            var h = new StubHandler().Hang().Hang();
            var api = Make.Api(h);
            api.RequestTimeout = TimeSpan.FromMilliseconds(50);
            api.PlayTimeout = TimeSpan.FromSeconds(5);
            // an ordinary call gives up after the short limit
            await Assert.ThrowsAsync<TimeoutException>(() => api.StatusAsync());
            // a call to a /play route is still waiting after that long, so only the caller's cancel ends it
            var cts = new System.Threading.CancellationTokenSource(TimeSpan.FromMilliseconds(300));
            var started = DateTime.UtcNow;
            await Assert.ThrowsAnyAsync<OperationCanceledException>(() => api.PostAsync<object>("/titles/t1/play", null, cts.Token));
            Assert.True(DateTime.UtcNow - started >= TimeSpan.FromMilliseconds(250));
        }

        [Fact]
        public async Task The_caller_cancelling_is_not_reported_as_a_timeout()
        {
            var h = new StubHandler().Hang();
            var cts = new System.Threading.CancellationTokenSource(TimeSpan.FromMilliseconds(30));
            await Assert.ThrowsAnyAsync<OperationCanceledException>(() => Make.Api(h).GetAsync<object>("/status", ct: cts.Token));
        }

        [Fact]
        public async Task Query_values_are_escaped_and_empty_ones_left_out()
        {
            var h = new StubHandler().Json("{}");
            await Make.Api(h).GetAsync<object>("/search", ApiClient.Query("q", "one piece", "cursor", null, "x", ""));
            Assert.Equal("/api/v1/search?q=one%20piece", h.Requests[0].PathAndQuery);
        }

        [Fact]
        public async Task Setup_posts_the_account_as_json_without_a_code()
        {
            var h = new StubHandler().Json("{\"needed\":true}").Json(Fixture.Read("login.json"));
            var api = Make.Api(h);
            Assert.True(await api.SetupNeededAsync());
            var r = await api.SetupAsync("joe", "pw");
            Assert.Equal("tok.abc", r.Token);
            Assert.Equal("/api/v1/auth/setup", h.Requests[1].PathAndQuery);
            Assert.Equal(HttpMethod.Post, h.Requests[1].Method);
            Assert.Equal("{\"username\":\"joe\",\"password\":\"pw\"}", h.Requests[1].Body);
        }

        [Fact]
        public async Task Login_sends_a_trimmed_two_step_code_only_when_there_is_one()
        {
            var h = new StubHandler().Json(Fixture.Read("login.json")).Json(Fixture.Read("login.json"));
            var api = Make.Api(h);
            await api.LoginAsync("joe", "pw", " 123456 ");
            await api.LoginAsync("joe", "pw", "  ");
            Assert.Equal("{\"username\":\"joe\",\"password\":\"pw\",\"code\":\"123456\"}", h.Requests[0].Body);
            Assert.Equal("{\"username\":\"joe\",\"password\":\"pw\"}", h.Requests[1].Body);
        }

        [Fact]
        public async Task Selecting_a_profile_posts_the_pin()
        {
            var h = new StubHandler().Json(Fixture.Read("profile_login.json"));
            var r = await Make.Api(h).SelectProfileAsync("p1", "1234");
            Assert.Equal("tok.p2", r.Token);
            Assert.Equal("/api/v1/auth/profile", h.Requests[0].PathAndQuery);
            Assert.Equal("{\"profileId\":\"p1\",\"pin\":\"1234\"}", h.Requests[0].Body);
        }

        [Fact]
        public async Task Selecting_a_profile_without_a_pin_leaves_it_out()
        {
            var h = new StubHandler().Json(Fixture.Read("profile_login.json"));
            await Make.Api(h).SelectProfileAsync("p2", "");
            Assert.Equal("{\"profileId\":\"p2\"}", h.Requests[0].Body);
        }

        [Fact]
        public async Task Profile_pin_and_rating_bodies_write_nulls_out()
        {
            var h = new StubHandler().Empty().Empty().Empty();
            var api = Make.Api(h);
            await api.SetProfilePinAsync("p1", null, "1234");
            await api.SetProfilePinAsync("p1", "5678", null);
            await api.SetProfileRatingAsync("p1", null);
            Assert.Equal(HttpMethod.Put, h.Requests[0].Method);
            Assert.Equal("/api/v1/profiles/p1/pin", h.Requests[0].PathAndQuery);
            Assert.Equal("{\"pin\":null,\"currentPin\":\"1234\"}", h.Requests[0].Body);
            Assert.Equal("{\"pin\":\"5678\"}", h.Requests[1].Body);
            Assert.Equal("{\"maxRating\":null}", h.Requests[2].Body);
        }

        [Fact]
        public async Task Creating_a_profile_and_choosing_the_default()
        {
            var h = new StubHandler().Json(Fixture.Read("profile_login.json")).Json(Fixture.Read("profile_login.json"));
            var api = Make.Api(h);
            await api.CreateProfileAsync("Sam", "PG");
            await api.SetDefaultProfileAsync("p1", false);
            Assert.Equal("{\"name\":\"Sam\",\"maxRating\":\"PG\"}", h.Requests[0].Body);
            Assert.Equal("/api/v1/profiles/p1/default", h.Requests[1].PathAndQuery);
            Assert.Equal("{\"default\":false}", h.Requests[1].Body);
        }

        [Fact]
        public async Task Renaming_a_profile_sends_only_the_name()
        {
            var h = new StubHandler().Json(Fixture.Read("profile_login.json"));
            await Make.Api(h).RenameProfileAsync("p1", "Sam");
            Assert.Equal(new HttpMethod("PATCH"), h.Requests[0].Method);
            Assert.Equal("/api/v1/profiles/p1", h.Requests[0].PathAndQuery);
            Assert.Equal("{\"name\":\"Sam\"}", h.Requests[0].Body);
        }

        [Fact]
        public async Task Editing_a_profile_sends_only_the_colour_and_icon_that_were_picked()
        {
            var h = new StubHandler().Json(Fixture.Read("profile_login.json"));
            await Make.Api(h).EditProfileAsync("p1", new ProfileEdit { Color = "#F472B6", Icon = "" });
            Assert.Equal(new HttpMethod("PATCH"), h.Requests[0].Method);
            Assert.Equal("/api/v1/profiles/p1", h.Requests[0].PathAndQuery);
            Assert.Equal("{\"color\":\"#F472B6\",\"icon\":\"\"}", h.Requests[0].Body);
        }

        [Fact]
        public void A_profile_shows_its_icon_or_else_the_first_letter()
        {
            var res = TachyonJson.Deserialize<LoginResponse>("{\"token\":\"t\",\"user\":{\"id\":\"u\",\"name\":\"j\"},\"profiles\":[{\"id\":\"p1\",\"name\":\"joe\",\"color\":\"#F472B6\",\"icon\":\"\\ud83d\\udc3c\"},{\"id\":\"p2\",\"name\":\"kid\"}]}");
            Assert.Equal("#F472B6", res.Profiles[0].Color);
            Assert.Equal("\U0001F43C", ProfileLook.Mark(res.Profiles[0].Name, res.Profiles[0].Icon));
            Assert.Equal("K", ProfileLook.Mark(res.Profiles[1].Name, res.Profiles[1].Icon));
        }

        [Fact]
        public async Task Preferences_send_only_what_was_given()
        {
            var h = new StubHandler().Json(Fixture.Read("preferences.json"));
            var p = await Make.Api(h).SetPreferencesAsync(autoSubtitles: true);
            Assert.Equal("{\"autoSubtitles\":true}", h.Requests[0].Body);
            Assert.Equal("fr", p.SubtitleLanguage);
        }

        [Fact]
        public async Task Backdrop_posters_become_absolute_and_a_failure_means_none()
        {
            var h = new StubHandler().Json("{\"posters\":[\"/api/v1/art/a\",\"/api/v1/art/b\"]}").Json("nonsense");
            var api = Make.Api(h);
            var posters = await api.BackdropPostersAsync("http://srv:8790/");
            Assert.Equal(new[] { "http://srv:8790/api/v1/art/a?w=360", "http://srv:8790/api/v1/art/b?w=360" }, posters);
            Assert.Empty(await api.BackdropPostersAsync("http://srv:8790"));
        }

        [Fact]
        public async Task The_server_is_up_only_when_health_answers()
        {
            var h = new StubHandler().Json("{}").Empty(HttpStatusCode.BadGateway);
            var api = Make.Api(h);
            Assert.True(await api.ServerUpAsync());
            Assert.False(await api.ServerUpAsync());
        }
    }
}
