using System;
using System.Collections.Generic;
using System.Linq;
using System.Net;
using System.Net.NetworkInformation;
using System.Net.Sockets;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;

namespace Tachyon.Core
{
    /// <summary>A Tachyon server found on the home network.</summary>
    public sealed class FoundServer
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
        public string Url { get; set; } = "";
    }

    /// <summary>
    /// Finding the server without typing its address. The server answers a UDP probe to port 7391
    /// ("who is TachyonServer?") with {id, name, port, v}; it also advertises _tachyon._tcp over mDNS, which the
    /// app browses with Windows' own DNS-SD watcher (see App/Services/ServerBrowser.cs). Both feed the same list.
    /// </summary>
    public static class ServerDiscovery
    {
        public const int ProbePort = 7391;
        public const string Probe = "who is TachyonServer?";
        public const string ServiceType = "_tachyon._tcp";

        /// <summary>A server's base URL; IPv6 literals get their brackets (and lose the zone).</summary>
        public static string UrlFor(string host, int port)
        {
            var h = host.Split('%')[0];
            return h.Contains(":") ? "http://[" + h + "]:" + port : "http://" + h + ":" + port;
        }

        /// <summary>The server behind a UDP answer that came from <paramref name="host"/>; null when it isn't a Tachyon answer.</summary>
        public static FoundServer ParseProbeReply(string text, string host)
        {
            JObject o;
            try { o = JObject.Parse(text); } catch (Exception) { return null; }
            var id = (string)o["id"];
            var port = (int?)o["port"] ?? 0;
            if (string.IsNullOrEmpty(id) || port < 1 || port > 65535) return null;
            return Make(id, (string)o["name"], host, port);
        }

        /// <summary>The server behind an mDNS answer: its TXT records plus the address and port it resolved to.</summary>
        public static FoundServer FromTxt(IDictionary<string, string> txt, string host, int port)
        {
            string id;
            if (!txt.TryGetValue("id", out id) || string.IsNullOrEmpty(id) || port < 1 || port > 65535) return null;
            string name;
            txt.TryGetValue("name", out name);
            return Make(id, name, host, port);
        }

        static FoundServer Make(string id, string name, string host, int port)
            => new FoundServer { Id = id, Name = string.IsNullOrWhiteSpace(name) ? "Tachyon" : name.Trim(), Url = UrlFor(host, port) };

        /// <summary>255.255.255.255 and every interface's own broadcast address.</summary>
        public static IReadOnlyList<IPEndPoint> BroadcastTargets()
        {
            var list = new List<IPAddress> { IPAddress.Broadcast };
            try
            {
                foreach (var ni in NetworkInterface.GetAllNetworkInterfaces())
                {
                    if (ni.OperationalStatus != OperationalStatus.Up || ni.NetworkInterfaceType == NetworkInterfaceType.Loopback) continue;
                    foreach (var ua in ni.GetIPProperties().UnicastAddresses)
                    {
                        if (ua.Address.AddressFamily != AddressFamily.InterNetwork || ua.IPv4Mask == null) continue;
                        var ip = ua.Address.GetAddressBytes();
                        var mask = ua.IPv4Mask.GetAddressBytes();
                        var b = new byte[4];
                        for (var i = 0; i < 4; i++) b[i] = (byte)(ip[i] | ~mask[i]);
                        list.Add(new IPAddress(b));
                    }
                }
            }
            catch (Exception) { }
            return list.Distinct().Select(a => new IPEndPoint(a, ProbePort)).ToList();
        }

        /// <summary>Sends the probe to every target (twice, a second apart) and reports each Tachyon answer until the time is up.</summary>
        public static async Task ProbeAsync(IEnumerable<IPEndPoint> targets, int timeoutMs, Action<FoundServer> onFound, CancellationToken ct = default(CancellationToken))
        {
            var ask = Encoding.UTF8.GetBytes(Probe);
            var list = targets.ToList();
            using (var udp = new UdpClient(0))
            {
                udp.EnableBroadcast = true;
                var end = DateTime.UtcNow.AddMilliseconds(timeoutMs);
                var sender = Task.Run(async () =>
                {
                    for (var i = 0; i < 2 && !ct.IsCancellationRequested; i++)
                    {
                        foreach (var t in list)
                        {
                            try { await udp.SendAsync(ask, ask.Length, t).ConfigureAwait(false); } catch (Exception) { }
                        }
                        await Task.Delay(1000).ConfigureAwait(false);
                    }
                });
                Task<UdpReceiveResult> receive = null;
                while (!ct.IsCancellationRequested)
                {
                    var left = end - DateTime.UtcNow;
                    if (left <= TimeSpan.Zero) break;
                    receive = udp.ReceiveAsync();
                    var done = await Task.WhenAny(receive, Task.Delay(left)).ConfigureAwait(false);
                    if (done != receive) break;
                    UdpReceiveResult r;
                    try { r = await receive.ConfigureAwait(false); receive = null; } catch (Exception) { receive = null; break; }
                    var s = ParseProbeReply(Encoding.UTF8.GetString(r.Buffer), r.RemoteEndPoint.Address.ToString());
                    if (s != null) onFound(s);
                }
                try { udp.Close(); } catch (Exception) { }
                // The receive still waiting when time ran out fails with "disposed" once the socket closes. Nobody
                // awaited it, which the platform reports as a crash ("a background task failed"): look at it here.
                if (receive != null) { try { await receive.ConfigureAwait(false); } catch (Exception) { } }
                try { await sender.ConfigureAwait(false); } catch (Exception) { }
            }
        }
    }
}
