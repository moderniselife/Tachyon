using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using Tachyon.Core;
using Windows.Devices.Enumeration;

namespace Tachyon.XboxNative.Services
{
    /// <summary>
    /// Browses mDNS / DNS-SD for _tachyon._tcp with Windows' own watcher (the Dnssd association endpoints; needs the
    /// privateNetworkClientServer capability the package already has). Each answer's TXT records carry id and name.
    /// Where the console's mDNS doesn't answer, the UDP probe in <see cref="ServerDiscovery"/> still finds the server.
    /// </summary>
    static class ServerBrowser
    {
        const string Selector =
            "System.Devices.AepService.ProtocolId:={4526e8c1-8aac-4153-9b16-55e86ada0e54} AND " +
            "System.Devices.Dnssd.Domain:=\"local\" AND System.Devices.Dnssd.ServiceName:=\"" + ServerDiscovery.ServiceType + "\"";

        static readonly string[] Properties =
        {
            "System.Devices.Dnssd.InstanceName", "System.Devices.Dnssd.PortNumber",
            "System.Devices.Dnssd.TextAttributes", "System.Devices.IpAddress",
        };

        public static async Task BrowseAsync(Action<FoundServer> onFound, int timeoutMs)
        {
            DeviceWatcher watcher;
            try { watcher = DeviceInformation.CreateWatcher(Selector, Properties, DeviceInformationKind.AssociationEndpointService); }
            catch (Exception) { return; }
            watcher.Added += (w, info) =>
            {
                try
                {
                    var txt = new Dictionary<string, string>();
                    var attrs = info.Properties.TryGetValue("System.Devices.Dnssd.TextAttributes", out var a) ? a as string[] : null;
                    foreach (var line in attrs ?? new string[0])
                    {
                        var eq = line.IndexOf('=');
                        if (eq > 0) txt[line.Substring(0, eq)] = line.Substring(eq + 1);
                    }
                    var port = info.Properties.TryGetValue("System.Devices.Dnssd.PortNumber", out var p) && p != null ? Convert.ToInt32(p) : 0;
                    var ips = info.Properties.TryGetValue("System.Devices.IpAddress", out var i) ? i as string[] : null;
                    var host = (ips ?? new string[0]).FirstOrDefault(x => !x.Contains(":")) ?? (ips ?? new string[0]).FirstOrDefault();
                    if (host == null) return;
                    var s = ServerDiscovery.FromTxt(txt, host, port);
                    if (s != null) onFound(s);
                }
                catch (Exception) { }
            };
            try { watcher.Start(); } catch (Exception) { return; }
            await Task.Delay(timeoutMs).ConfigureAwait(false);
            try { watcher.Stop(); } catch (Exception) { }
        }
    }
}
