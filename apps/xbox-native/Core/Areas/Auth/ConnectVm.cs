using System;
using System.Collections.Generic;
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
        IReadOnlyList<string> found = new string[0];

        public ConnectVm(ApiClient api, SessionStore store)
        {
            this.api = api;
            this.store = store;
        }

        public string Input { get => input; set => Set(ref input, value ?? ""); }
        public bool Checking { get => checking; private set => Set(ref checking, value); }
        public bool Scanning { get => scanning; private set => Set(ref scanning, value); }
        public string Error { get => error; set => Set(ref error, value); }
        public IReadOnlyList<string> Found { get => found; private set => Set(ref found, value); }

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

        /// <summary>Looks for a server under the usual names on the default port.</summary>
        public async Task ScanAsync()
        {
            Scanning = true; Found = new string[0];
            var hits = new List<string>();
            foreach (var host in new[] { "tachyon.local", "tachyon", "homeserver.local", "schrodrive.local" })
            {
                var baseUrl = "http://" + host + ":" + Urls.DefaultPort;
                try { await api.SetupNeededAsync(baseUrl); hits.Add(baseUrl); }
                catch (Exception) { }
            }
            Found = hits;
            Scanning = false;
            if (hits.Count == 0)
                Error = "No Tachyon server found automatically. Type its address, e.g. 192.168.1.20 (port " + Urls.DefaultPort + ").";
        }
    }
}
