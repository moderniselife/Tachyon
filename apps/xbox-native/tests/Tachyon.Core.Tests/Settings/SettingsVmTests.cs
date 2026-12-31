using System;
using System.Linq;
using System.Net;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class SettingsVmTests
    {
        static readonly Func<int, CancellationToken, Task> NoWait = (ms, ct) => { ct.ThrowIfCancellationRequested(); return Task.CompletedTask; };
        const string Prefs = "{\"subtitleLanguage\":\"en\",\"autoSubtitles\":false,\"noKids\":false}";
        const string Status = "{\"version\":\"1.2.3\",\"sources\":[{\"name\":\"Drive\",\"online\":true,\"latencyMs\":40}]}";
        const string Unlinked = "{\"linked\":false,\"hint\":\"Send this code to the Tachyon helper on Discord.\"}";

        // a signed-in session on a server (the client refuses to send without an address)
        static TachyonSession Signed(StubHandler h, out MemoryKeyValueStore plain)
        {
            var s = Make.Session(h, out plain, out var secret);
            plain.Set("server", "http://srv:8790");
            secret.Set("token", "tok");
            return s;
        }

        static SettingsVm Vm(StubHandler h, out MemoryKeyValueStore plain)
        {
            var s = Signed(h, out plain);
            return new SettingsVm(s.Api, s.Store, NoWait);
        }

        [Fact]
        public async Task Starting_loads_the_status_the_preferences_and_discord()
        {
            var h = new StubHandler().Json(Prefs).Json(Unlinked).Json(Status);
            var vm = Vm(h, out _);
            await vm.StartAsync();
            Assert.Equal("1.2.3", vm.Status.Version);
            Assert.Equal("en", vm.Prefs.SubtitleLanguage);
            Assert.False(vm.Discord.Linked);
            Assert.False(vm.StatusLoading);
        }

        [Fact]
        public async Task A_server_without_discord_leaves_that_section_out_and_the_rest_works()
        {
            var vm = Vm(new StubHandler().Json(Prefs).Json("{}", HttpStatusCode.NotFound).Json(Status), out _);
            await vm.StartAsync();
            Assert.Null(vm.Discord);
            Assert.NotNull(vm.Prefs);
        }

        [Fact]
        public async Task A_status_that_fails_says_so_in_plain_words()
        {
            var vm = Vm(new StubHandler().Json(Prefs).Json(Unlinked).Throw(new System.Net.Http.HttpRequestException("x")), out _);
            await vm.StartAsync();
            Assert.Null(vm.Status);
            Assert.False(string.IsNullOrEmpty(vm.StatusError));
        }

        [Fact]
        public async Task Changing_the_subtitle_language_saves_only_it()
        {
            var h = new StubHandler().Json(Prefs).Json(Unlinked).Json(Status).Json("{\"subtitleLanguage\":\"fr\",\"autoSubtitles\":false,\"noKids\":false}");
            var vm = Vm(h, out _);
            await vm.StartAsync();
            await vm.SetSubtitleLanguageAsync("fr");
            var sent = h.Requests.Last();
            Assert.Equal(System.Net.Http.HttpMethod.Put, sent.Method);
            Assert.Equal("/api/v1/preferences", sent.Uri.AbsolutePath);
            Assert.Contains("\"subtitleLanguage\":\"fr\"", sent.Body.Replace(" ", ""));
            Assert.DoesNotContain("autoSubtitles", sent.Body);
            Assert.Equal("fr", vm.Prefs.SubtitleLanguage);
        }

        [Fact]
        public async Task Always_on_subtitles_wait_for_a_language()
        {
            var h = new StubHandler().Json("{\"subtitleLanguage\":\"\",\"autoSubtitles\":false,\"noKids\":false}").Json(Unlinked).Json(Status);
            var vm = Vm(h, out _);
            await vm.StartAsync();
            var before = h.Requests.Count;
            await vm.SetAutoSubtitlesAsync(true);
            Assert.Equal(before, h.Requests.Count);
        }

        [Fact]
        public async Task A_change_that_doesnt_save_keeps_the_old_value_and_says_why()
        {
            var h = new StubHandler().Json(Prefs).Json(Unlinked).Json(Status).Throw(new System.Net.Http.HttpRequestException("x"));
            var vm = Vm(h, out _);
            await vm.StartAsync();
            await vm.SetNoKidsAsync(true);
            Assert.False(vm.Prefs.NoKids);
            Assert.False(string.IsNullOrEmpty(vm.Message));
        }

        [Fact]
        public async Task A_code_is_shown_until_it_is_used()
        {
            var h = new StubHandler()
                .Json("{\"code\":\"K7M2QX\",\"hint\":\"Send this code to the Tachyon helper on Discord.\"}")
                .Json(Unlinked)
                .Json("{\"linked\":true,\"discordId\":\"1\"}");
            var vm = Vm(h, out _);
            await vm.LinkDiscordAsync();
            Assert.Null(vm.Code);
            Assert.True(vm.Discord.Linked);
            Assert.Equal("/api/v1/me/discord/code", h.Requests[0].Uri.AbsolutePath);
        }

        [Fact]
        public async Task A_code_nobody_uses_goes_away_after_ten_minutes()
        {
            var h = new StubHandler().Json("{\"code\":\"K7M2QX\"}");
            for (var i = 0; i < SettingsVm.WatchTimes; i++) h.Json(Unlinked);
            var vm = Vm(h, out _);
            await vm.LinkDiscordAsync();
            Assert.Null(vm.Code);
            Assert.Null(vm.Discord);
            Assert.Equal(SettingsVm.WatchTimes + 1, h.Requests.Count);
        }

        [Fact]
        public async Task Cancelling_takes_the_code_away_and_stops_asking()
        {
            var gate = new TaskCompletionSource<bool>();
            var h = new StubHandler().Json("{\"code\":\"K7M2QX\"}");
            var s = Signed(h, out _);
            var vm = new SettingsVm(s.Api, s.Store, async (ms, ct) => { await gate.Task; ct.ThrowIfCancellationRequested(); });
            var running = vm.LinkDiscordAsync();
            while (vm.Code == null) await Task.Delay(5);
            vm.CancelDiscordCode();
            gate.SetResult(true);
            await running;
            Assert.Null(vm.Code);
            Assert.Single(h.Requests);
        }

        [Fact]
        public async Task A_code_that_cannot_be_made_says_so()
        {
            var vm = Vm(new StubHandler().Throw(new System.Net.Http.HttpRequestException("x")), out _);
            await vm.LinkDiscordAsync();
            Assert.Equal("Couldn't get a code. Try again.", vm.DiscordError);
            Assert.Null(vm.Code);
        }

        [Fact]
        public async Task Unlinking_shows_the_link_button_again()
        {
            var h = new StubHandler().Json(Prefs).Json("{\"linked\":true,\"discordId\":\"1\"}").Json(Status).Empty();
            var vm = Vm(h, out _);
            await vm.StartAsync();
            await vm.UnlinkDiscordAsync();
            Assert.Equal(System.Net.Http.HttpMethod.Delete, h.Requests.Last().Method);
            Assert.False(vm.Discord.Linked);
        }

        [Fact]
        public void The_code_hint_tells_the_person_to_say_link_and_the_code()
        {
            var plain = SettingsVm.CodeHint(new DiscordCode { Code = "K7M2QX", Hint = "Send this code to the Tachyon helper on Discord." });
            Assert.Contains("Say: link K7M2QX.", plain);
            Assert.Contains("ten minutes", plain);
            // an admin's own wording that already says it is left alone
            var own = SettingsVm.CodeHint(new DiscordCode { Code = "K7M2QX", Hint = "Message Ari: link CODE" });
            Assert.Contains("Message Ari: link K7M2QX.", own);
            Assert.DoesNotContain("Say:", own);
        }

        [Fact]
        public void Volume_and_who_is_watching_are_kept_on_this_device()
        {
            var vm = Vm(new StubHandler(), out var plain);
            vm.SetEvenOutVolume(false);
            Assert.Equal("0", plain.Get("even_out_volume"));
            vm.SetKeepSurround(true);
            Assert.Equal("1", plain.Get("keep_surround"));
            vm.SetKeepSurround(null);
            Assert.Equal("auto", plain.Get("keep_surround"));
        }

        [Fact]
        public async Task Opening_as_a_profile_sets_it_as_the_default_and_warns_about_a_pin()
        {
            var login = "{\"token\":\"t\",\"user\":{\"id\":\"u\",\"name\":\"A\"},\"profiles\":[{\"id\":\"p1\",\"name\":\"One\",\"isDefault\":false},{\"id\":\"p2\",\"name\":\"Two\",\"hasPin\":true,\"isDefault\":true}]}";
            var h = new StubHandler().Json(login);
            var s = Signed(h, out _);
            var vm = new SettingsVm(s.Api, s.Store, NoWait);
            await vm.OpensInAsync("p2", null);
            Assert.Equal("p2", SettingsVm.OpensIn(s.Store.Current));
            Assert.Contains("PIN", vm.Message);
        }

        [Fact]
        public async Task Choosing_to_be_asked_ends_the_account_default()
        {
            var login = "{\"token\":\"t\",\"user\":{\"id\":\"u\",\"name\":\"A\"},\"profiles\":[{\"id\":\"p1\",\"name\":\"One\",\"isDefault\":false}]}";
            var h = new StubHandler().Json(login);
            var s = Signed(h, out _);
            var vm = new SettingsVm(s.Api, s.Store, NoWait);
            await vm.OpensInAsync("ask", "p1");
            Assert.Equal("ask", SettingsVm.OpensIn(s.Store.Current));
            await vm.OpensInAsync("last", null);
            Assert.Equal("last", SettingsVm.OpensIn(s.Store.Current));
        }

        const string Hide = "{\"categories\":[{\"id\":\"anime\",\"name\":\"Anime\",\"group\":\"Genres\",\"hidden\":true},{\"id\":\"dark\",\"name\":\"Dark\",\"group\":\"Moods\",\"hidden\":false}]}";

        [Fact]
        public async Task The_hide_list_is_read_and_saved_whole()
        {
            var before = CategoryPills.HiddenVersion;
            var h = new StubHandler().Json(Hide).Json(Hide);
            var vm = Vm(h, out _);
            await vm.LoadHideAsync();
            Assert.Equal(new[] { true, false }, vm.HideRows.Select(r => r.Hidden).ToArray());
            await vm.ToggleHiddenAsync("dark");
            var sent = h.Requests[1];
            Assert.Equal("PUT", sent.Method.Method);
            Assert.Equal("/api/v1/categories/hidden", sent.Uri.AbsolutePath);
            Assert.Equal("{\"ids\":[\"anime\",\"dark\"]}", sent.Body.Replace(" ", "").Replace("\r", "").Replace("\n", ""));
            Assert.True(CategoryPills.HiddenVersion > before, "cached screens read again");
        }

        [Fact]
        public async Task Adding_an_email_sends_it_and_says_to_open_the_link()
        {
            var h = new StubHandler().Json("{\"email\":null,\"confirmed\":false,\"signInEnabled\":true}")
                .Json("{\"email\":null,\"confirmed\":false,\"pending\":\"amy@example.org\",\"signInEnabled\":true}");
            var vm = Vm(h, out _);
            await vm.LoadEmailAsync();
            Assert.Null(vm.Email.Email);
            await vm.SaveEmailAsync(" amy@example.org ");
            var sent = h.Requests.Last();
            Assert.Equal(System.Net.Http.HttpMethod.Put, sent.Method);
            Assert.Equal("/api/v1/me/email", sent.Uri.AbsolutePath);
            Assert.Contains("amy@example.org", sent.Body);
            Assert.Contains("amy@example.org", vm.EmailNote);
        }

        [Fact]
        public async Task Something_that_is_not_an_address_is_not_sent()
        {
            var h = new StubHandler();
            var vm = Vm(h, out _);
            await vm.SaveEmailAsync("nope");
            Assert.Empty(h.Requests);
            Assert.Equal("Type your email address.", vm.EmailNote);
        }

        [Fact]
        public async Task Removing_an_email_deletes_it_and_looks_again()
        {
            var h = new StubHandler().Json("", HttpStatusCode.NoContent).Json("{\"email\":null,\"confirmed\":false}");
            var vm = Vm(h, out _);
            await vm.RemoveEmailAsync();
            Assert.Equal(System.Net.Http.HttpMethod.Delete, h.Requests[0].Method);
            Assert.Equal("/api/v1/me/email", h.Requests[0].Uri.AbsolutePath);
            Assert.Null(vm.Email.Email);
        }

        [Fact]
        public void The_relay_page_for_a_TV_keeps_the_code_after_the_hash()
        {
            Assert.Equal("https://relay.example.org/tv#c=AB2C3D", PairTv.RelayLink("https://relay.example.org/", "ab2-c3d"));
        }
    }
}
