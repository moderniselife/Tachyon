using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>The "Connect to your server" screen's logic (Android's ConnectVm).</summary>
    public sealed class ConnectVm : Observable
    {
        readonly ApiClient api;
        readonly SessionStore store;
        string input = "", error;
        bool checking, scanning;
        IReadOnlyList<FoundServer> found = new FoundServer[0];

        public ConnectVm(ApiClient api, SessionStore store)
        {
            this.api = api;
            this.store = store;
        }

        public string Input { get => input; set => Set(ref input, value ?? ""); }
        public bool Checking { get => checking; private set => Set(ref checking, value); }
        public bool Scanning { get => scanning; private set => Set(ref scanning, value); }
        public string Error { get => error; set => Set(ref error, value); }
        public IReadOnlyList<FoundServer> Found { get => found; private set => Set(ref found, value); }

        /// <summary>Checks that a Tachyon server answers at the typed address and keeps it. True when it worked.</summary>
        public async Task<bool> ConnectAsync()
        {
            var baseUrl = Urls.NormalizeServer(Input);
            if (baseUrl == null) { Error = "Enter a server address, like 192.168.1.20"; return false; }
            Checking = true; Error = null;
            try
            {
                await api.SetupNeededAsync(baseUrl);
                store.SetServer(baseUrl);
                return true;
            }
            catch (Exception e)
            {
                Error = Friendly.Message(e);
                return false;
            }
            finally { Checking = false; }
        }

        /// <summary>
        /// Looks for servers on the home network for a few seconds: the UDP probe here, and (on the console) Windows'
        /// DNS-SD watcher through <see cref="Browse"/>. The list fills as they answer; a server seen both ways is listed once.
        /// </summary>
        public async Task ScanAsync(int seconds = 6)
        {
            Scanning = true; Error = null; Found = new FoundServer[0];
            var list = new List<FoundServer>();
            Action<FoundServer> add = s =>
            {
                lock (list)
                {
                    if (list.Any(x => x.Id == s.Id)) return;
                    list.Add(s);
                    Found = list.ToList();
                }
            };
            try
            {
                var tasks = new List<Task> { Task.Run(() => ServerDiscovery.ProbeAsync(ServerDiscovery.BroadcastTargets(), seconds * 1000, add)) };
                if (Browse != null) tasks.Add(Task.Run(() => Browse(add, seconds * 1000)));
                await Task.WhenAll(tasks.Select(t => t.ContinueWith(x => { }))).ConfigureAwait(false);
            }
            finally { Scanning = false; }
        }

        /// <summary>mDNS browsing supplied by the app (Windows.Networking.ServiceDiscovery.Dnssd); reports servers until the time is up.</summary>
        public Func<Action<FoundServer>, int, Task> Browse { get; set; }
    }
}
