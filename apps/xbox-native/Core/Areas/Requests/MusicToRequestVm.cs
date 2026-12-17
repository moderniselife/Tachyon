using System;
using System.Collections.Generic;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>
    /// An artist's or album's page for music the server doesn't have (MusicToRequestVm in Android's MusicToRequest.kt): their songs,
    /// albums and singles, and Request for the artist, each album or a single song. The parameter is the MusicBrainz id.
    /// </summary>
    public sealed class MusicToRequestVm : Observable
    {
        readonly ApiClient api;
        readonly string mbid;
        RqMusicArtistPage artist;
        RqMusicAlbumPage albumPage;
        string loadError;
        bool loading = true;
        string pending;
        string error;

        public MusicToRequestVm(ApiClient api, string mbid, bool album)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            this.mbid = mbid ?? "";
            IsAlbum = album;
        }

        public bool IsAlbum { get; }
        public RqMusicArtistPage Artist { get => artist; private set => Set(ref artist, value); }
        public RqMusicAlbumPage AlbumPage { get => albumPage; private set => Set(ref albumPage, value); }
        public bool Loading { get => loading; private set => Set(ref loading, value); }
        public string LoadError { get => loadError; private set => Set(ref loadError, value); }
        /// <summary>"artist", "album" or a song's id: what is being requested right now.</summary>
        public string Pending { get => pending; private set => Set(ref pending, value); }
        public string Error { get => error; private set => Set(ref error, value); }
        /// <summary>What was asked for on this page ("artist", "album" or a song's id) to its status.</summary>
        public Dictionary<string, string> Asked { get; } = new Dictionary<string, string>();

        public string AskedStatus(string key, string fromServer) => Asked.TryGetValue(key, out var s) ? s : fromServer;

        public async Task StartAsync()
        {
            Loading = true;
            LoadError = null;
            try
            {
                if (IsAlbum) AlbumPage = await api.RqMusicAlbumPageAsync(mbid);
                else Artist = await api.RqMusicArtistPageAsync(mbid);
            }
            catch (Exception e) { LoadError = Friendly.Message(e); }
            Loading = false;
        }

        /// <summary>Asks for an artist (and new albums), an album or a song (kind "track"). One at a time.</summary>
        public async Task RequestAsync(string kind, string id, string key)
        {
            if (Pending != null) return;
            Pending = key;
            Error = null;
            try
            {
                var r = await api.RqRequestMusicAsync(kind, id, kind == "artist");
                Asked[key] = r?.Status ?? "pending";
                Notify(nameof(Asked));
            }
            catch (Exception e) { Error = Friendly.Message(e); }
            finally { Pending = null; }
        }
    }
}
