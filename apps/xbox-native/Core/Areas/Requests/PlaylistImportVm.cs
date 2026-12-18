using System;
using System.Collections.Generic;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>"Import a playlist" on the Music tab of Requests (PlaylistImportVm in Android's PlaylistImportUi.kt).</summary>
    public sealed class PlaylistImportVm : Observable
    {
        readonly ApiClient api;
        RqPlaylistImports data;
        string error;
        bool starting;
        string signature = "";
        string mode = "off";

        public PlaylistImportVm(ApiClient api) { this.api = api ?? throw new ArgumentNullException(nameof(api)); }

        /// <summary>null until loaded (or when this server has no imports).</summary>
        public RqPlaylistImports Data { get => data; private set => Set(ref data, value); }
        public string Error { get => error; private set => Set(ref error, value); }
        public bool Starting { get => starting; private set => Set(ref starting, value); }
        /// <summary>What is typed in the link box. Not announced: typing must not redraw the screen.</summary>
        public string Url { get; set; } = "";
        /// <summary>The sync choice for the next import.</summary>
        public string Mode { get => mode; set => Set(ref mode, value); }
        /// <summary>Imports whose "not found" list is open.</summary>
        public HashSet<string> Opened { get; } = new HashSet<string>();

        /// <summary>Whether to show the section: the server allows imports and has YouTube.</summary>
        public bool Available => Data == null || (Data.Enabled && Data.Youtube);
        public bool AnyBusy => Data != null && Data.AnyBusy;

        public async Task RefreshAsync()
        {
            RqPlaylistImports d;
            try { d = await api.RqPlaylistImportsAsync(); }
            catch (Exception) { return; } // an older server has no imports: the section just doesn't fill
            var sig = RqImportLogic.Signature(d);
            if (sig == signature && Data != null) return;
            signature = sig;
            Data = d;
        }

        public async Task StartAsync()
        {
            if (Starting || !RqImportLogic.LooksLikePlaylistLink(Url)) return;
            Starting = true;
            Error = null;
            try
            {
                await api.RqImportPlaylistAsync(Url.Trim(), Mode);
                Url = "";
                await RefreshAsync();
            }
            catch (Exception e) { Error = Friendly.Message(e); }
            finally { Starting = false; }
        }

        public async Task SetSyncAsync(RqPlaylistImport i, string mode)
        {
            if (i.SyncMode == mode) return;
            try { await api.RqSetImportSyncAsync(i.Id, mode); }
            catch (Exception e) { Error = Friendly.Message(e); }
            await RefreshAsync();
        }

        public async Task StopAsync(RqPlaylistImport i)
        {
            try { await api.RqStopImportAsync(i.Id); }
            catch (Exception e) { Error = Friendly.Message(e); }
            await RefreshAsync();
        }

        public void ToggleUnmatched(RqPlaylistImport i)
        {
            if (!Opened.Remove(i.Id)) Opened.Add(i.Id);
            Notify(nameof(Opened));
        }
    }
}
