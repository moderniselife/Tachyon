using System;
using System.Net.Http;
using System.Net.Sockets;
using System.Threading.Tasks;
using Newtonsoft.Json;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class FriendlyTests
    {
        [Fact]
        public void The_servers_own_words_are_kept()
        {
            Assert.Equal("no such title", Friendly.Message(new ApiException(404, "not_found", "no such title")));
        }

        [Fact]
        public void Timeouts_and_refused_connections_say_the_server_cannot_be_reached()
        {
            Assert.Equal("Can't reach the server.", Friendly.Message(new TimeoutException()));
            Assert.Equal("Can't reach the server.", Friendly.Message(new TaskCanceledException()));
            Assert.Equal("Can't reach the server.", Friendly.Message(new HttpRequestException("x", new SocketException((int)SocketError.ConnectionRefused))));
            Assert.Equal("Can't reach the server.", Friendly.Message(new HttpRequestException("x")));
        }

        [Fact]
        public void An_unknown_host_says_to_check_the_address()
        {
            Assert.Equal("Can't find that server. Check the address.", Friendly.Message(new HttpRequestException("x", new SocketException((int)SocketError.HostNotFound))));
            // the Windows HTTP stack reports it as an HRESULT
            var win = new System.Runtime.InteropServices.COMException("name not resolved", unchecked((int)0x80072EE7));
            Assert.Equal("Can't find that server. Check the address.", Friendly.Message(new HttpRequestException("x", win)));
        }

        [Fact]
        public void A_page_that_is_not_Tachyon_is_explained()
        {
            Assert.Contains("doesn't look like a Tachyon server", Friendly.Message(new JsonReaderException("bad")));
        }

        [Fact]
        public void Anything_else_uses_its_message_or_a_fallback()
        {
            Assert.Equal("boom", Friendly.Message(new InvalidOperationException("boom")));
            Assert.Equal("Something went wrong.", Friendly.Message(new InvalidOperationException("")));
            Assert.Equal("Something went wrong.", Friendly.Message(null));
        }
    }
}
