using System.Collections.Generic;
using System.Linq;
using System.Net;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class DubTests
    {
        const string Languages = "{\"enabled\":true,\"languages\":[{\"code\":\"en\",\"name\":\"English\",\"voice\":\"v1\"},{\"code\":\"ar-EG\",\"name\":\"Arabic (Egyptian)\",\"voice\":\"v2\"}],"
            + "\"mixes\":[{\"id\":\"duck\",\"name\":\"With the original sound underneath\"},{\"id\":\"voice\",\"name\":\"Voices only\"}],\"preferred\":{\"language\":\"ar-EG\",\"mix\":\"voice\"}}";
        const string Play = "{\"id\":\"s1\",\"tracks\":[{\"index\":1,\"type\":\"audio\",\"codec\":\"aac\",\"language\":\"eng\",\"default\":true},"
            + "{\"index\":5000,\"type\":\"audio\",\"codec\":\"aac\",\"language\":\"ar-EG\",\"title\":\"Arabic (Egyptian) (dub)\",\"generated\":\"ai-dub\",\"state\":\"pending\"},"
            + "{\"index\":5001,\"type\":\"audio\",\"codec\":\"aac\",\"language\":\"ar-EG\",\"title\":\"Arabic (Egyptian) (dub, voice only)\",\"generated\":\"ai-dub\",\"state\":\"pending\"}]}";

        static PlaySession Session() => TachyonJson.Deserialize<PlaySession>(Play);

        static DubStatus Status(string state, double? eta = null) => new DubStatus { State = state, EtaSecs = eta };

        // ---- the server's answers ----

        [Fact]
        public async Task The_languages_the_mixes_and_the_saved_choice_are_read()
        {
            var h = new StubHandler().Json(Languages);
            var l = await Make.Api(h).DubLanguagesAsync();
            Assert.Equal("/api/v1/ai/dub/languages", h.Requests[0].PathAndQuery);
            Assert.True(l.Enabled);
            Assert.Equal(new[] { "en", "ar-EG" }, l.Languages.Select(x => x.Code).ToArray());
            Assert.Equal("voice", l.Preferred.Mix);
        }

        [Fact]
        public async Task A_server_without_dubbing_answers_null_not_an_error()
        {
            var h = new StubHandler().Json("{}", HttpStatusCode.NotFound).Json("{}", HttpStatusCode.NotFound);
            var api = Make.Api(h);
            Assert.Null(await api.DubLanguagesAsync());
            Assert.Null(await api.AiStatusAsync());
        }

        [Fact]
        public async Task Starting_a_dub_sends_the_session_language_mix_and_place()
        {
            var h = new StubHandler().Json("{\"state\":\"preparing\",\"leadSecs\":30,\"etaSecs\":18,\"language\":\"ar-EG\",\"mix\":\"duck\",\"reloadPlaylist\":false}");
            var s = await Make.Api(h).DubStartAsync("s1", "ar-EG", "duck", 65000);
            Assert.Equal("/api/v1/ai/dub/start", h.Requests[0].PathAndQuery);
            Assert.Equal("POST", h.Requests[0].Method.Method);
            Assert.Equal("{\"session\":\"s1\",\"language\":\"ar-EG\",\"positionMs\":65000,\"mix\":\"duck\"}", h.Requests[0].Body);
            Assert.Equal("preparing", s.State);
            Assert.Equal(18, s.EtaSecs);
        }

        [Fact]
        public async Task The_status_is_read_from_the_sessions_route_and_failure_means_null()
        {
            var h = new StubHandler().Json("{\"state\":\"stopped\",\"leadSecs\":0,\"etaSecs\":null,\"error\":null}").Throw(new System.Net.Http.HttpRequestException("x"));
            var api = Make.Api(h);
            Assert.Equal("stopped", (await api.DubStatusAsync("s 1")).State);
            Assert.Equal("/api/v1/ai/dub/s%201/status", h.Requests[0].Uri.AbsolutePath);
            Assert.Null(await api.DubStatusAsync("s1"));
        }

        [Fact]
        public async Task Dub_preferences_send_only_what_was_given_and_null_clears_the_language()
        {
            var h = new StubHandler().Json("{\"dubLanguage\":\"en\",\"dubMix\":\"voice\"}").Json("{}").Json("{}");
            var api = Make.Api(h);
            var p = await api.SetDubPreferencesAsync(language: "en", mix: "voice");
            Assert.Equal("{\"dubLanguage\":\"en\",\"dubMix\":\"voice\"}", h.Requests[0].Body);
            Assert.Equal("en", p.DubLanguage);
            await api.SetDubPreferencesAsync(clearLanguage: true);
            Assert.Equal("{\"dubLanguage\":null}", h.Requests[1].Body);
            await api.SetDubPreferencesAsync(mix: "duck");
            Assert.Equal("{\"dubMix\":\"duck\"}", h.Requests[2].Body);
        }

        [Fact]
        public void A_session_separates_its_dub_tracks_from_the_files_audio()
        {
            var s = Session();
            Assert.Equal(new[] { 1 }, s.AudioTracks.Select(t => t.Index).ToArray());
            Assert.Equal(new[] { 5000, 5001 }, s.DubTracks.Select(t => t.Index).ToArray());
            Assert.Equal("ar-EG", DubLogic.StreamLanguage(s.DubTracks));
        }

        // ---- what to show ----

        [Fact]
        public void Dubbing_is_hidden_unless_the_server_has_it_on_and_this_profile_may_use_it()
        {
            var on = new AiStatus { Enabled = true, Features = new AiFeatures { Dubbing = true } };
            var off = new AiStatus { Enabled = true, Features = new AiFeatures { Dubbing = false } };
            var langs = TachyonJson.Deserialize<DubLanguages>(Languages);
            Assert.True(DubLogic.Offered(on, langs));
            Assert.False(DubLogic.Offered(off, langs));
            Assert.False(DubLogic.Offered(null, langs));
            Assert.False(DubLogic.Offered(on, null));
            Assert.False(DubLogic.Offered(on, new DubLanguages { Enabled = false }));
            Assert.False(DubLogic.Offered(on, new DubLanguages { Enabled = true, KidsBlocked = true, Languages = langs.Languages }));
            Assert.False(DubLogic.Offered(on, new DubLanguages { Enabled = true }));
        }

        [Fact]
        public void The_state_line_is_plain_words()
        {
            Assert.Equal("Dub starting, about 20 s. The original sound plays meanwhile.", DubLogic.StateLine(Status("preparing", 19.6), false));
            Assert.Equal("Dub starting. The original sound plays meanwhile.", DubLogic.StateLine(Status("preparing"), false));
            Assert.StartsWith("Dub catching up", DubLogic.StateLine(Status("preparing", 5), true));
            Assert.StartsWith("Monthly AI limit reached", DubLogic.StateLine(Status("stopped"), true));
            Assert.StartsWith("The dub could not be made", DubLogic.StateLine(new DubStatus { State = "failed", Error = "provider 502 at 10.0.0.1" }, false));
            Assert.DoesNotContain("502", DubLogic.StateLine(new DubStatus { State = "failed", Error = "provider 502" }, false));
            Assert.Null(DubLogic.StateLine(Status("ready"), true));
            Assert.Null(DubLogic.StateLine(Status("idle"), false));
            Assert.Null(DubLogic.StateLine(null, false));
        }

        [Fact]
        public void A_language_shows_by_its_name_from_the_server_or_by_its_tag()
        {
            var langs = TachyonJson.Deserialize<DubLanguages>(Languages).Languages;
            Assert.Equal("Arabic (Egyptian)", DubLogic.LanguageName(langs, "ar-eg"));
            Assert.Equal("xx", DubLogic.LanguageName(langs, "xx"));
            Assert.True(DubLogic.SameLanguage("ar-EG", "ar-eg"));
            Assert.False(DubLogic.SameLanguage(null, null));
        }

        // ---- the player's audio tracks ----

        [Fact]
        public void The_dub_is_found_among_the_players_tracks_by_name_then_by_order()
        {
            var dubs = Session().DubTracks.ToList();
            var byName = new List<string> { "Original", "Arabic (Egyptian) (dub)", "Arabic (Egyptian) (dub, voice only)" };
            Assert.Equal(1, DubLogic.PlayerOrdinal(byName, dubs, dubs[0]));
            Assert.Equal(2, DubLogic.PlayerOrdinal(byName, dubs, dubs[1]));
            Assert.Equal(0, DubLogic.OriginalOrdinal(byName));
            // names the player changed: Original first, then the renditions in playlist order
            var renamed = new List<string> { "Audio 1", "Audio 2", "Audio 3" };
            Assert.Equal(1, DubLogic.PlayerOrdinal(renamed, dubs, dubs[0]));
            Assert.Equal(2, DubLogic.PlayerOrdinal(renamed, dubs, dubs[1]));
            Assert.Equal(0, DubLogic.OriginalOrdinal(renamed));
            // too few tracks to be sure
            Assert.Equal(-1, DubLogic.PlayerOrdinal(new List<string> { "Audio 1" }, dubs, dubs[0]));
        }

        [Fact]
        public void Missing_dub_tracks_ask_for_the_servers_fallback_but_only_when_a_dub_is_offered()
        {
            var dubs = Session().DubTracks.ToList();
            Assert.True(DubLogic.NeedsSeparateOriginal(new List<string> { "Audio 1" }, dubs));
            Assert.True(DubLogic.NeedsSeparateOriginal(new List<string>(), dubs));
            Assert.False(DubLogic.NeedsSeparateOriginal(new List<string> { "Original", "Arabic (Egyptian) (dub)", "Arabic (Egyptian) (dub, voice only)" }, dubs));
            Assert.False(DubLogic.NeedsSeparateOriginal(new List<string> { "Audio 1" }, new List<PlayTrack>()));
        }

        [Fact]
        public void The_fallback_address_keeps_what_was_there()
        {
            Assert.Equal("http://srv/api/v1/hls/s1/master.m3u8?originalAudio=separate", DubLogic.SeparateOriginalUrl("http://srv/api/v1/hls/s1/master.m3u8"));
            Assert.Equal("http://srv/m.m3u8?a=1&originalAudio=separate", DubLogic.SeparateOriginalUrl("http://srv/m.m3u8?a=1"));
            Assert.Equal("http://srv/m.m3u8?originalAudio=separate", DubLogic.SeparateOriginalUrl("http://srv/m.m3u8?originalAudio=separate"));
        }

        [Fact]
        public void The_mix_of_a_track_and_the_track_of_a_mix_agree()
        {
            var dubs = Session().DubTracks.ToList();
            Assert.Equal("duck", DubLogic.MixOf(dubs[0]));
            Assert.Equal("voice", DubLogic.MixOf(dubs[1]));
            Assert.Equal(5001, DubLogic.TrackFor(dubs, "voice").Index);
            Assert.Equal(5000, DubLogic.TrackFor(dubs, null).Index);
            Assert.Null(DubLogic.TrackFor(new List<PlayTrack>(), "duck"));
        }

        // ---- settings ----

        static readonly System.Func<int, CancellationToken, Task> NoWait = (ms, ct) => Task.CompletedTask;

        static SettingsVm Vm(StubHandler h)
        {
            var s = Make.Session(h, out var plain, out var secret);
            plain.Set("server", "http://srv:8790");
            secret.Set("token", "tok");
            return new SettingsVm(s.Api, s.Store, NoWait);
        }

        const string Prefs = "{\"subtitleLanguage\":\"en\",\"autoSubtitles\":false,\"noKids\":false,\"dubLanguage\":\"ar-EG\",\"dubMix\":\"voice\"}";

        [Fact]
        public async Task Settings_offers_dubbing_only_when_the_server_does()
        {
            var vm = Vm(new StubHandler().Json("{\"enabled\":true,\"features\":{\"dubbing\":true}}").Json(Languages));
            await vm.LoadDubAsync();
            Assert.NotNull(vm.Dub);
            Assert.Equal(2, vm.Dub.Languages.Count);

            var off = Vm(new StubHandler().Json("{\"enabled\":true,\"features\":{\"dubbing\":false}}"));
            await off.LoadDubAsync();
            Assert.Null(off.Dub);

            var kids = Vm(new StubHandler().Json("{\"enabled\":true,\"features\":{\"dubbing\":true}}").Json("{\"enabled\":false,\"languages\":[],\"kidsBlocked\":true}"));
            await kids.LoadDubAsync();
            Assert.Null(kids.Dub);

            var old = Vm(new StubHandler().Json("{}", HttpStatusCode.NotFound));
            await old.LoadDubAsync();
            Assert.Null(old.Dub);
        }

        [Fact]
        public async Task Choosing_a_default_language_and_mix_saves_them_on_the_profile()
        {
            var h = new StubHandler().Json(Prefs).Json("{}", HttpStatusCode.NotFound).Json("{\"version\":\"1\",\"sources\":[]}").Json("{\"subtitleLanguage\":\"en\",\"dubLanguage\":\"en\",\"dubMix\":\"voice\"}").Json("{\"dubLanguage\":\"en\",\"dubMix\":\"duck\"}").Json("{\"dubLanguage\":null,\"dubMix\":\"duck\"}");
            var vm = Vm(h);
            await vm.StartAsync();
            Assert.Equal("ar-EG", vm.DubLanguage);
            Assert.Equal("voice", vm.DubMix);
            await vm.SetDubLanguageAsync("en");
            Assert.Equal("{\"dubLanguage\":\"en\"}", h.Requests[3].Body);
            Assert.Equal("en", vm.DubLanguage);
            await vm.SetDubMixAsync("duck");
            Assert.Equal("{\"dubMix\":\"duck\"}", h.Requests[4].Body);
            await vm.SetDubLanguageAsync("");
            Assert.Equal("{\"dubLanguage\":null}", h.Requests[5].Body);
            Assert.Equal("", vm.DubLanguage);
        }
    }
}
