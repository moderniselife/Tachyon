using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>The artist-albums fold-out under an artist: loading, the albums, or why not.</summary>
    public sealed class ArtistAlbumsState
    {
        public bool Loading { get; set; }
        public List<RqMusicAlbum> Albums { get; set; }
        public string Error { get; set; }
    }

    /// <summary>Music on the Requests screen (MusicRequestsVm in Android's MusicRequestsUi.kt): MusicBrainz search, album and artist requests, your requests.</summary>
    public sealed class MusicRequestsVm : Observable
    {
        readonly ApiClient api;
        RqMusicSearch results;
        RequestSearchState state = RequestSearchState.Idle;
        string searchError;
        RqMusicRequestList mine;
        string mineError;
        List<RqMusicRequest> waiting = new List<RqMusicRequest>();
        string pending;
        string error;
        bool watch = true;
        int version;
        PlaylistImportVm import;

        public MusicRequestsVm(ApiClient api) { this.api = api ?? throw new ArgumentNullException(nameof(api)); }

        /// <summary>How long typing has to pause before a search starts (350 ms; tests use zero).</summary>
        public TimeSpan Debounce { get; set; } = TimeSpan.FromMilliseconds(350);

        public RqMusicSearch Results { get => results; private set => Set(ref results, value); }
        public RequestSearchState State { get => state; private set => Set(ref state, value); }
        public string SearchError { get => searchError; private set => Set(ref searchError, value); }
        /// <summary>This account's music requests; null until loaded.</summary>
        public RqMusicRequestList Mine { get => mine; private set => Set(ref mine, value); }
        public string MineError { get => mineError; private set => Set(ref mineError, value); }
        /// <summary>For a manager: everyone's requests still waiting for a yes or no.</summary>
        public List<RqMusicRequest> Waiting { get => waiting; private set => Set(ref waiting, value); }
        /// <summary>The key ("album-mbid") being requested right now, or null.</summary>
        public string Pending { get => pending; private set => Set(ref pending, value); }
        public string Error { get => error; private set => Set(ref error, value); }
        /// <summary>Request an artist's new albums too (on by default).</summary>
        public bool Watch { get => watch; set => Set(ref watch, value); }
        /// <summary>Artist albums opened, by artist id.</summary>
        public Dictionary<string, ArtistAlbumsState> Albums { get; } = new Dictionary<string, ArtistAlbumsState>();
        /// <summary>What was requested in this visit: "album-mbid" to its status.</summary>
        public Dictionary<string, string> Asked { get; } = new Dictionary<string, string>();

        /// <summary>Importing a playlist from YouTube, made when first shown.</summary>
        public PlaylistImportVm Import
        {
            get
            {
                if (import == null)
                {
                    import = new PlaylistImportVm(api);
                    import.PropertyChanged += (s, e) => Notify(nameof(Import));
                }
                return import;
            }
        }

        public static string Key(string kind, string mbid) => kind + "-" + mbid;

        /// <summary>A hit's status: asked for in this visit, or already asked for before.</summary>
        public string AskedStatus(string kind, string mbid, string fromServer) =>
            Asked.TryGetValue(Key(kind, mbid), out var s) ? s : fromServer;

        public async Task RefreshAsync()
        {
            await Import.RefreshAsync();
            try
            {
                Mine = await api.RqMusicRequestsAsync();
                MineError = null;
            }
            catch (Exception e) { MineError = Friendly.Message(e); return; }
            if (Mine != null && Mine.CanManage)
            {
                try { Waiting = (await api.RqMusicRequestsAsync(true)).Requests.Where(r => r.Status == "pending" && r.ParentId == null).ToList(); }
                catch (Exception) { Waiting = new List<RqMusicRequest>(); }
            }
            else Waiting = new List<RqMusicRequest>();
        }

        /// <summary>The text changed. Searches once typing pauses (or at once with <paramref name="immediate"/>); under two letters clears the results.</summary>
        public async Task OnQueryAsync(string text, bool immediate = false)
        {
            var ticket = ++version;
            var q = (text ?? "").Trim();
            if (q.Length < 2)
            {
                Results = null;
                State = RequestSearchState.Idle;
                SearchError = null;
                return;
            }
            if (!immediate && Debounce > TimeSpan.Zero) await Task.Delay(Debounce);
            if (ticket != version) return;
            State = RequestSearchState.Loading;
            try
            {
                var found = await api.RqMusicSearchAsync(q);
                if (ticket != version) return;
                Results = found;
                SearchError = null;
                State = RequestSearchState.Done;
            }
            catch (Exception e)
            {
                if (ticket != version) return;
                SearchError = Friendly.Message(e);
                State = RequestSearchState.Failed;
            }
        }

        /// <summary>Opens or closes an artist's albums.</summary>
        public async Task ToggleAlbumsAsync(string artist)
        {
            if (Albums.Remove(artist)) { Notify(nameof(Albums)); return; }
            Albums[artist] = new ArtistAlbumsState { Loading = true };
            Notify(nameof(Albums));
            ArtistAlbumsState done;
            try { done = new ArtistAlbumsState { Albums = (await api.RqArtistAlbumsAsync(artist)).Albums }; }
            catch (Exception e) { done = new ArtistAlbumsState { Error = Friendly.Message(e) }; }
            if (!Albums.ContainsKey(artist)) return; // closed meanwhile
            Albums[artist] = done;
            Notify(nameof(Albums));
        }

        /// <summary>Asks for an artist (every studio album, and new ones when <see cref="Watch"/> is on) or an album. One at a time.</summary>
        public async Task RequestAsync(string kind, string mbid)
        {
            if (Pending != null) return;
            var key = Key(kind, mbid);
            Pending = key;
            Error = null;
            try
            {
                var r = await api.RqRequestMusicAsync(kind, mbid, kind == "artist" && Watch);
                Asked[key] = r?.Status ?? "pending";
                Notify(nameof(Asked));
                await RefreshAsync();
            }
            catch (Exception e) { Error = Friendly.Message(e); }
            finally { Pending = null; }
        }

        /// <summary>approve, decline or remove, then reload.</summary>
        public async Task ActAsync(RqMusicRequest r, string action)
        {
            try { await api.RqMusicRequestActionAsync(r.Id, action); }
            catch (Exception e) { Error = Friendly.Message(e); }
            await RefreshAsync();
        }
    }
}
