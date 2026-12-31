using System.Net;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class SessionTests
    {
        static LoginResponse Login(string file = "login.json") => TachyonJson.Deserialize<LoginResponse>(Fixture.Read(file));

        [Fact]
        public void The_token_goes_to_the_secret_store_and_nothing_else_does()
        {
            var plain = new MemoryKeyValueStore(); var secret = new MemoryKeyValueStore();
            var store = new SessionStore(plain, secret);
            store.SetServer("http://srv:8790");
            store.SetLogin(Login());
            Assert.Equal("tok.abc", secret.Get("token"));
            Assert.Null(plain.Get("token"));
            Assert.DoesNotContain("tok.abc", plain.Get("user") + plain.Get("profiles"));
        }

        [Fact]
        public void A_stored_session_reads_back()
        {
            var store = new SessionStore(new MemoryKeyValueStore(), new MemoryKeyValueStore());
            Assert.False(store.Current.SignedIn);
            store.SetServer("http://srv:8790");
            store.SetProfileSession(Login("profile_login.json"), "p2");
            var s = store.Current;
            Assert.True(s.SignedIn);
            Assert.Equal("tok.p2", s.Token);
            Assert.Equal("p2", s.ProfileId);
            Assert.Equal("Kid", s.Profile.Name);
            Assert.True(s.User.Admin);
            var conn = s.ToConn();
            Assert.Equal(("http://srv:8790", "tok.p2", "p2"), (conn.BaseUrl, conn.Token, conn.ProfileId));
        }

        [Fact]
        public void A_new_login_forgets_the_earlier_profile_choice()
        {
            var store = new SessionStore(new MemoryKeyValueStore(), new MemoryKeyValueStore());
            store.SetProfile("p2");
            store.SetLogin(Login());
            Assert.Null(store.Current.ProfileId);
            Assert.Equal("Joe", store.Current.Profile.Name); // falls back to the first
            Assert.Equal("p1", store.Current.ToConn().ProfileId);
        }

        [Fact]
        public void Sign_out_keeps_the_server_and_clearing_it_forgets_that_too()
        {
            var store = new SessionStore(new MemoryKeyValueStore(), new MemoryKeyValueStore());
            store.SetServer("http://srv:8790");
            store.SetLogin(Login());
            store.SetAccent(AppSettings.Accents[2]);
            var changes = 0;
            store.Changed += () => changes++;
            store.SignOut();
            Assert.Equal("http://srv:8790", store.Current.ServerUrl);
            Assert.False(store.Current.SignedIn);
            Assert.Empty(store.Current.Profiles);
            Assert.Null(store.Current.User);
            Assert.Equal(AppSettings.Accents[2], store.Current.Accent); // a device choice, not the account's
            store.ClearServer();
            Assert.Null(store.Current.ServerUrl);
            Assert.Equal(2, changes);
        }

        [Fact]
        public void Device_choices_have_defaults_and_persist()
        {
            var store = new SessionStore(new MemoryKeyValueStore(), new MemoryKeyValueStore());
            Assert.True(store.Current.EvenOutVolume);
            Assert.Null(store.Current.KeepSurround);   // Automatic until chosen
            Assert.True(store.Current.AskProfileOnLaunch);
            Assert.Equal(AppSettings.Accents[0], store.Current.Accent);
            store.SetEvenOutVolume(false); store.SetAskProfileOnLaunch(false); store.SetKeepSurround(true);
            Assert.True(store.Current.KeepSurround);
            store.SetKeepSurround(false);
            Assert.False(store.Current.KeepSurround);
            store.SetKeepSurround(null);
            Assert.Null(store.Current.KeepSurround);
            store.SetKeepSurround(true);
            Assert.False(store.Current.EvenOutVolume);
            Assert.False(store.Current.AskProfileOnLaunch);
        }

        [Fact]
        public void Damaged_stored_json_reads_as_nothing()
        {
            var plain = new MemoryKeyValueStore();
            plain.Set("user", "{not json"); plain.Set("profiles", "[[");
            var s = new SessionStore(plain, new MemoryKeyValueStore()).Current;
            Assert.Null(s.User);
            Assert.Empty(s.Profiles);
        }

        [Fact]
        public async Task A_401_signs_out_and_says_so()
        {
            var h = new StubHandler().Json("{\"error\":{\"code\":\"unauthorized\",\"message\":\"expired\"}}", HttpStatusCode.Unauthorized);
            var session = Make.Session(h, out _, out _);
            session.Store.SetServer("http://srv:8790");
            session.Store.SetLogin(Login());
            var signedOut = 0;
            session.SignedOut += () => signedOut++;
            await Assert.ThrowsAsync<ApiException>(() => session.Api.StatusAsync());
            Assert.Equal(1, signedOut);
            Assert.False(session.Store.Current.SignedIn);
            Assert.Equal("http://srv:8790", session.Store.Current.ServerUrl);
        }

        [Fact]
        public async Task The_client_follows_the_store()
        {
            var h = new StubHandler().Json("{}");
            var session = Make.Session(h, out _, out _);
            session.Store.SetServer("http://srv:8790");
            session.Store.SetProfileSession(Login("profile_login.json"), "p2");
            await session.Api.StatusAsync();
            Assert.Equal("Bearer tok.p2", h.Requests[0].Request.Headers.Authorization.ToString());
            Assert.Equal("p2", h.Requests[0].Header("X-Tachyon-Profile"));
        }
    }

    public class AuthFlowTests
    {
        static AppSettings Signed(params Profile[] profiles) => new AppSettings
        {
            ServerUrl = "http://srv", Token = "t", Profiles = new System.Collections.Generic.List<Profile>(profiles),
        };

        [Fact]
        public void Steps_run_connect_then_sign_in_then_profile()
        {
            Assert.Equal(AuthStep.Connect, AuthFlow.Next(new AppSettings(), false, false));
            Assert.Equal(AuthStep.SignIn, AuthFlow.Next(new AppSettings { ServerUrl = "http://srv" }, false, false));
            var two = Signed(new Profile { Id = "a" }, new Profile { Id = "b" });
            Assert.Equal(AuthStep.ChooseProfile, AuthFlow.Next(two, false, false));
            two.ProfileId = "a";
            Assert.Equal(AuthStep.Done, AuthFlow.Next(two, true, true));
        }

        [Fact]
        public void The_default_profile_opens_without_asking_unless_it_has_a_pin()
        {
            var s = Signed(new Profile { Id = "a", IsDefault = true }, new Profile { Id = "b" });
            Assert.Equal(AuthStep.DefaultProfile, AuthFlow.Next(s, false, false));
            Assert.Equal(AuthStep.ChooseProfile, AuthFlow.Next(s, false, true));
            var pinned = Signed(new Profile { Id = "a", IsDefault = true, HasPin = true }, new Profile { Id = "b" });
            Assert.Equal(AuthStep.ChooseProfile, AuthFlow.Next(pinned, false, false));
        }

        [Fact]
        public void With_asking_turned_off_one_chosen_profile_goes_straight_in()
        {
            var s = Signed(new Profile { Id = "a" }, new Profile { Id = "b" });
            s.AskProfileOnLaunch = false; s.ProfileId = "b";
            Assert.Equal(AuthStep.Done, AuthFlow.Next(s, false, true));
            s.ProfileId = null;
            Assert.Equal(AuthStep.ChooseProfile, AuthFlow.Next(s, false, true));
        }
    }
}

namespace Tachyon.Core.Tests
{
    public class ServerListTests
    {
        static LoginResponse Login(string token, string name) => new LoginResponse
        {
            Token = token, User = new User { Name = name }, Profiles = new System.Collections.Generic.List<Profile> { new Profile { Id = "p-" + name, Name = name } },
        };

        [Fact]
        public void Switching_gives_each_server_its_own_sign_in_back()
        {
            var store = new SessionStore(new MemoryKeyValueStore(), new MemoryKeyValueStore());
            store.SetServer("http://a:8790"); store.SetLogin(Login("tok-a", "Ann")); store.SetProfile("p-Ann");
            store.JoinServer("http://b:8790", Login("tok-b", "Bob"));
            Assert.Equal("http://b:8790", store.Current.ServerUrl);
            Assert.Equal("tok-b", store.Current.Token);
            Assert.Equal("http://a:8790", Assert.Single(store.OtherServers).Url);

            store.SwitchServer("http://a:8790");
            Assert.Equal("tok-a", store.Current.Token);
            Assert.Equal("p-Ann", store.Current.ProfileId);
            Assert.Equal("Ann", store.Current.User.Name);
            Assert.Equal("http://b:8790", Assert.Single(store.OtherServers).Url);
            store.SwitchServer("http://b:8790");
            Assert.Equal("tok-b", store.Current.Token);
        }

        [Fact]
        public void Removing_a_server_signs_out_of_that_one_only_and_adding_keeps_the_current()
        {
            var store = new SessionStore(new MemoryKeyValueStore(), new MemoryKeyValueStore());
            store.SetServer("http://a:8790"); store.SetLogin(Login("tok-a", "Ann"));
            store.AddServer();
            Assert.Null(store.Current.ServerUrl);
            store.SetServer("http://b:8790"); store.SetLogin(Login("tok-b", "Bob"));
            store.RemoveServer("http://a:8790");
            Assert.Empty(store.OtherServers);
            Assert.Equal("tok-b", store.Current.Token);
            store.AddServer();
            store.SetServer("http://a:8790");   // gone: needs a new sign-in
            Assert.Null(store.Current.Token);
        }
    }
}
