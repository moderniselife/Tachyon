using System.Net.Http;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class ConnectVmTests
    {
        [Fact]
        public async Task A_bare_address_gets_the_default_port_and_is_kept_once_a_server_answers()
        {
            var h = new StubHandler().Json("{\"needed\":false}");
            var s = Make.Session(h, out _, out _);
            var vm = new ConnectVm(s.Api, s.Store) { Input = "192.168.1.20" };
            Assert.True(await vm.ConnectAsync());
            Assert.Equal("http://192.168.1.20:8790/api/v1/auth/setup", h.Requests[0].Uri.ToString());
            Assert.Equal("http://192.168.1.20:8790", s.Store.Current.ServerUrl);
            Assert.Null(vm.Error);
        }

        [Fact]
        public async Task Nothing_typed_asks_for_an_address()
        {
            var s = Make.Session(new StubHandler(), out _, out _);
            var vm = new ConnectVm(s.Api, s.Store);
            Assert.False(await vm.ConnectAsync());
            Assert.Equal("Enter a server address, like 192.168.1.20", vm.Error);
        }

        [Fact]
        public async Task A_server_that_does_not_answer_is_not_kept()
        {
            var h = new StubHandler().Throw(new HttpRequestException("x"));
            var s = Make.Session(h, out _, out _);
            var vm = new ConnectVm(s.Api, s.Store) { Input = "nowhere.local" };
            Assert.False(await vm.ConnectAsync());
            Assert.Equal("Can't reach the server.", vm.Error);
            Assert.Null(s.Store.Current.ServerUrl);
            Assert.False(vm.Checking);
        }

        [Fact]
        public async Task A_web_page_that_is_not_Tachyon_is_not_kept()
        {
            var h = new StubHandler().Json("<html>router login</html>");
            var s = Make.Session(h, out _, out _);
            var vm = new ConnectVm(s.Api, s.Store) { Input = "192.168.1.1" };
            Assert.False(await vm.ConnectAsync());
            Assert.Contains("Tachyon", vm.Error);
            Assert.Null(s.Store.Current.ServerUrl);
        }
    }
}
