using System.Net;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class AuthVmTests
    {
        const string TwoFactor = "{\"error\":{\"code\":\"two_factor_required\",\"message\":\"code needed\"}}";

        static (AuthVm vm, SessionStore store, StubHandler h) Setup(StubHandler h)
        {
            var s = Make.Session(h, out var plain, out var secret);
            s.Store.SetServer("http://srv:8790");
            return (new AuthVm(s.Api, s.Store), s.Store, h);
        }

        [Fact]
        public async Task Blank_fields_are_refused_without_asking_the_server()
        {
            var (vm, _, h) = Setup(new StubHandler());
            Assert.False(await vm.SubmitAsync(" ", "pw"));
            Assert.Equal("Enter a username and password", vm.Error);
            Assert.Empty(h.Requests);
        }

        [Fact]
        public async Task Sign_in_stores_the_account_and_token()
        {
            var (vm, store, h) = Setup(new StubHandler().Json("{\"needed\":false}").Json(Fixture.Read("login.json")));
            await vm.LoadAsync();
            Assert.False(vm.NeedsSetup);
            Assert.True(await vm.SubmitAsync(" joe ", "pw"));
            Assert.Equal("{\"username\":\"joe\",\"password\":\"pw\"}", h.Requests[1].Body);
            var s = store.Current;
            Assert.True(s.SignedIn);
            Assert.Equal("tok.abc", s.Token);
            Assert.Equal(2, s.Profiles.Count);
        }

        [Fact]
        public async Task First_run_creates_the_account_instead()
        {
            var (vm, store, h) = Setup(new StubHandler().Json("{\"needed\":true}").Json(Fixture.Read("login.json")));
            await vm.LoadAsync();
            Assert.True(vm.NeedsSetup);
            Assert.True(await vm.SubmitAsync("joe", "pw"));
            Assert.Equal("/api/v1/auth/setup", h.Requests[1].PathAndQuery);
        }

        [Fact]
        public async Task If_the_server_cannot_be_asked_it_is_treated_as_set_up()
        {
            var (vm, _, _) = Setup(new StubHandler().Json("<html>", HttpStatusCode.BadGateway));
            await vm.LoadAsync();
            Assert.False(vm.NeedsSetup);
        }

        [Fact]
        public async Task Two_step_sign_in_asks_for_the_code_then_sends_it()
        {
            var (vm, store, h) = Setup(new StubHandler().Json(TwoFactor, HttpStatusCode.Unauthorized).Json(Fixture.Read("login.json")));
            Assert.False(await vm.SubmitAsync("joe", "pw"));
            Assert.True(vm.NeedsCode);
            Assert.Null(vm.Error); // asking for the code is not an error
            Assert.False(await vm.SubmitAsync("joe", "pw", ""));
            Assert.Equal("Enter the code from your authenticator app", vm.Error);
            Assert.True(await vm.SubmitAsync("joe", "pw", "123456"));
            Assert.False(vm.NeedsCode);
            Assert.Contains("\"code\":\"123456\"", h.Requests[1].Body);
            Assert.True(store.Current.SignedIn);
        }

        [Fact]
        public async Task A_wrong_code_says_so()
        {
            var (vm, _, _) = Setup(new StubHandler().Json(TwoFactor, HttpStatusCode.Unauthorized).Json(TwoFactor, HttpStatusCode.Unauthorized));
            await vm.SubmitAsync("joe", "pw");
            await vm.SubmitAsync("joe", "pw", "000000");
            Assert.Contains("not right", vm.Error);
            Assert.True(vm.NeedsCode);
        }

        [Fact]
        public async Task Too_many_attempts_and_wrong_passwords_are_explained()
        {
            var (vm, store, _) = Setup(new StubHandler()
                .Json("{\"error\":{\"code\":\"rate_limited\",\"message\":\"slow\"}}", (HttpStatusCode)429)
                .Json("{\"error\":{\"code\":\"bad_credentials\",\"message\":\"Wrong username or password\"}}", HttpStatusCode.Unauthorized));
            await vm.SubmitAsync("joe", "pw");
            Assert.Equal("Too many attempts. Wait a few minutes and try again.", vm.Error);
            await vm.SubmitAsync("joe", "pw");
            Assert.Equal("Wrong username or password", vm.Error);
            Assert.False(store.Current.SignedIn);
        }
    }
}
