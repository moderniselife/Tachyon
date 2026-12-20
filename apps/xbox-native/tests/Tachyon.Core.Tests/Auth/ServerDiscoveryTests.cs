using System.Collections.Generic;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class ServerDiscoveryTests
    {
        [Fact]
        public void A_udp_answer_becomes_a_server_at_the_sender_address()
        {
            var s = ServerDiscovery.ParseProbeReply("{\"id\":\"abc123\",\"name\":\"Home\",\"port\":8790,\"v\":\"1\"}", "192.168.1.20");
            Assert.Equal("abc123", s.Id);
            Assert.Equal("Home", s.Name);
            Assert.Equal("http://192.168.1.20:8790", s.Url);
        }

        [Theory]
        [InlineData("hello")]
        [InlineData("{\"id\":\"\",\"name\":\"x\",\"port\":8790}")]
        [InlineData("{\"id\":\"a\",\"name\":\"x\",\"port\":0}")]
        [InlineData("{\"Address\":\"http://10.0.0.2:8096\",\"Id\":\"x\",\"Name\":\"jf\"}")]
        public void Answers_that_are_not_Tachyon_are_ignored(string text)
        {
            Assert.Null(ServerDiscovery.ParseProbeReply(text, "10.0.0.2"));
        }

        [Fact]
        public void Ipv6_hosts_get_brackets_and_lose_the_zone()
        {
            Assert.Equal("http://[fe80::1]:8790", ServerDiscovery.UrlFor("fe80::1%12", 8790));
        }

        [Fact]
        public void Mdns_text_records_give_the_same_server()
        {
            var s = ServerDiscovery.FromTxt(new Dictionary<string, string> { ["id"] = "abc", ["name"] = "Home", ["v"] = "1" }, "10.0.0.5", 8790);
            Assert.Equal("http://10.0.0.5:8790", s.Url);
            Assert.Null(ServerDiscovery.FromTxt(new Dictionary<string, string> { ["name"] = "x" }, "10.0.0.5", 8790));
            Assert.Equal("Tachyon", ServerDiscovery.FromTxt(new Dictionary<string, string> { ["id"] = "a" }, "10.0.0.5", 8790).Name);
        }

        [Fact]
        public async Task A_probe_over_udp_finds_a_server_that_answers_and_ignores_one_that_does_not()
        {
            using (var server = new UdpClient(new IPEndPoint(IPAddress.Loopback, 0)))
            {
                var target = (IPEndPoint)server.Client.LocalEndPoint;
                var answering = Task.Run(async () =>
                {
                    while (true)
                    {
                        UdpReceiveResult r;
                        try { r = await server.ReceiveAsync(); } catch { return; }
                        if (Encoding.UTF8.GetString(r.Buffer) != ServerDiscovery.Probe) continue;
                        var reply = Encoding.UTF8.GetBytes("{\"id\":\"abc123\",\"name\":\"Home\",\"port\":8790,\"v\":\"1\"}");
                        await server.SendAsync(reply, reply.Length, r.RemoteEndPoint);
                    }
                });
                var found = new List<FoundServer>();
                await ServerDiscovery.ProbeAsync(new[] { target }, 2500, s => { lock (found) found.Add(s); });
                server.Close();
                Assert.NotEmpty(found);
                Assert.Equal("Home", found[0].Name);
                Assert.Equal("http://127.0.0.1:8790", found[0].Url);
            }
        }
    }
}

namespace Tachyon.Core.Tests
{
    public class InviteLinkTests
    {
        [Fact]
        public void The_address_shown_is_host_and_port_only()
        {
            var l = InviteLink.Parse("tachyon://join?s=https%3A%2F%2Fu%3Apw%40tv.example.com%3A8443%2Fx&c=ABCD2345");
            Assert.Equal("tv.example.com:8443", l.Address);
        }

        [Fact]
        public void The_landing_page_link_gives_server_code_and_name()
        {
            var l = InviteLink.Parse("https://" + InviteLink.LandingHost + "/join#s=https%3A%2F%2Ftv%2Eexample%2Ecom%3A8443&c=abcd2345&n=Home%20%26%20Co");
            Assert.Equal("https://tv.example.com:8443", l.Server);
            Assert.Equal("ABCD2345", l.Code);
            Assert.Equal("Home & Co", l.Name);
        }

        [Fact]
        public void The_app_link_gives_the_same_and_anything_else_is_not_an_invite()
        {
            var l = InviteLink.Parse("tachyon://join?s=http%3A%2F%2F10.0.0.2%3A8790&c=ABCD2345");
            Assert.Equal("http://10.0.0.2:8790", l.Server);
            Assert.Equal("a Tachyon server", l.Name);
            foreach (var t in new[] { null, "", "hello", "https://example.com/join#s=http%3A%2F%2Fa%3A1&c=ABCD2345", "tachyon://join?s=javascript%3Aalert(1)&c=ABCD2345", "tachyon://join?s=http%3A%2F%2Fa%3A1&c=x", "tachyon://party/ABCDEF" })
                Assert.Null(InviteLink.Parse(t));
        }

        [Fact]
        public async System.Threading.Tasks.Task An_invite_request_to_another_server_carries_no_sign_in()
        {
            var h = new StubHandler().Json("{\"valid\":true,\"serverName\":\"Friends\"}");
            var info = await Make.Api(h).InviteInfoAsync("http://10.0.0.9:8790", "ABCD2345");
            Assert.True(info.Valid);
            Assert.Equal("Friends", info.ServerName);
            Assert.Equal("http://10.0.0.9:8790/api/v1/auth/invite/ABCD2345", h.Requests[0].Uri.ToString());
            Assert.Null(h.Requests[0].Header("Authorization"));
            Assert.Null(h.Requests[0].Header("X-Tachyon-Profile"));
        }

        [Fact]
        public async System.Threading.Tasks.Task A_probe_that_runs_out_of_time_leaves_no_failed_task_behind()
        {
            // the receive still waiting when the socket closes used to fail unobserved, which the app reported as a crash
            var unobserved = new List<System.Exception>();
            System.EventHandler<UnobservedTaskExceptionEventArgs> watch = (s, e) => { lock (unobserved) unobserved.Add(e.Exception); };
            TaskScheduler.UnobservedTaskException += watch;
            try
            {
                await ServerDiscovery.ProbeAsync(new[] { new IPEndPoint(IPAddress.Loopback, 9) }, 300, x => { });
                for (var i = 0; i < 3; i++) { System.GC.Collect(); System.GC.WaitForPendingFinalizers(); await Task.Delay(50); }
            }
            finally { TaskScheduler.UnobservedTaskException -= watch; }
            Assert.Empty(unobserved);
        }
    }
}
