using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>The words and small decisions of the music playlists (web/src/pages/media/MusicPlaylists.tsx).</summary>
    public static class MusicPlaylistLogic
    {
        public const string NoPlaylists = "No playlists yet. Create one here, or add tracks from an album with Add to playlist.";
        public const string EmptyPlaylist = "This playlist is empty. Add tracks from an album page with Add to playlist.";

        /// <summary>Under a playlist's name: "12 tracks".</summary>
        public static string CountLine(int tracks) => ListsLogic.Plural(tracks, "track", "tracks");

        /// <summary>"Playlist · 12 tracks · 45 min".</summary>
        public static string Meta(MusicPlaylistDetail d) =>
            string.Join(" · ", new[] { "Playlist", CountLine(d.TrackCount), d.DurationMs > 0 ? ListsLogic.Runtime(d.DurationMs) : null }.Where(s => !string.IsNullOrWhiteSpace(s)));

        /// <summary>The placeholder row for songs still to arrive; null when none are.</summary>
        public static string WaitingText(int waiting) =>
            waiting <= 0 ? null : waiting == 1 ? "1 song is still on its way. It joins the playlist by itself when it arrives." : waiting + " songs are still on their way. They join the playlist by themselves when they arrive.";

        /// <summary>The entry ids with the one at <paramref name="from"/> moved to <paramref name="to"/> (as the web's moved()).</summary>
        public static List<string> Moved(IList<string> ids, int from, int to)
        {
            var list = ids.ToList();
            if (from < 0 || from >= list.Count || to < 0 || to >= list.Count || from == to) return list;
            var item = list[from];
            list.RemoveAt(from);
            list.Insert(to, item);
            return list;
        }

        /// <summary>The cover to show for a playlist: the first album cover, or null.</summary>
        public static string Cover(IList<string> covers) => covers != null && covers.Count > 0 ? covers[0] : null;

        public static List<TitlePlaylist> ForPicker(IEnumerable<MusicPlaylistCard> cards) =>
            cards.Select(c => new TitlePlaylist { Id = c.Id, Name = c.Name, Count = c.TrackCount }).ToList();
    }

    /// <summary>The Playlists tab of Music: the list, making a new one, and "Import a playlist".</summary>
    public sealed class MusicPlaylistsVm : Observable
    {
        readonly ApiClient api;
        List<MusicPlaylistCard> playlists;
        bool loading = true;
        string error;

        public MusicPlaylistsVm(ApiClient api)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            Import = new PlaylistImportVm(api);
        }

        public PlaylistImportVm Import { get; }
        /// <summary>null until loaded.</summary>
        public List<MusicPlaylistCard> Playlists { get => playlists; private set => Set(ref playlists, value); }
        public bool Loading { get => loading; private set => Set(ref loading, value); }
        public string Error { get => error; private set => Set(ref error, value); }

        public async Task StartAsync()
        {
            Loading = true;
            try
            {
                Playlists = await api.MusicPlaylistsAsync();
                Error = null;
            }
            catch (Exception e) { Error = Friendly.Message(e); }
            finally { Loading = false; }
            await Import.RefreshAsync();
        }

        /// <summary>While an import runs: the list changes as songs arrive, so ask again quietly (the list only redraws when it changed).</summary>
        public async Task PollAsync()
        {
            if (!Import.AnyBusy) return;
            try
            {
                var fresh = await api.MusicPlaylistsAsync();
                if (Signature(fresh) != Signature(Playlists)) Playlists = fresh;
            }
            catch (Exception) { /* the next poll tries again */ }
            await Import.RefreshAsync();
        }

        static string Signature(List<MusicPlaylistCard> l) =>
            l == null ? "" : string.Join(";", l.Select(c => c.Id + "," + c.Name + "," + c.TrackCount + "," + MusicPlaylistLogic.Cover(c.Covers)));

        /// <summary>Makes a playlist and reloads. The new playlist's id, or null (with <see cref="Error"/> set) when it failed.</summary>
        public async Task<string> CreateAsync(string name)
        {
            name = (name ?? "").Trim();
            if (name.Length == 0) return null;
            try
            {
                var made = await api.CreateMusicPlaylistAsync(name);
                await StartAsync();
                return made?.Id;
            }
            catch (Exception e)
            {
                Error = Friendly.Message(e);
                return null;
            }
        }
    }

    /// <summary>One music playlist: its tracks, the songs still to come, its import, and renaming, removing, moving and deleting.</summary>
    public sealed class MusicPlaylistVm : Observable
    {
        readonly ApiClient api;
        MusicPlaylistDetail detail;
        bool loading = true;
        string error;
        bool busy;

        public MusicPlaylistVm(ApiClient api, string id)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            PlaylistId = id;
            Import = new PlaylistImportVm(api);
        }

        public string PlaylistId { get; }
        public PlaylistImportVm Import { get; }
        public MusicPlaylistDetail Detail { get => detail; private set => Set(ref detail, value); }
        public bool Loading { get => loading; private set => Set(ref loading, value); }
        public string Error { get => error; private set => Set(ref error, value); }
        /// <summary>True while a change is being sent (a second tap on Up or Down must wait for the first).</summary>
        public bool Busy { get => busy; private set => Set(ref busy, value); }

        /// <summary>This playlist's import, when it came from one and the server still lists it.</summary>
        public RqPlaylistImport ImportInfo =>
            Detail?.ImportId == null ? null : Import.Data?.Imports.FirstOrDefault(i => i.Id == Detail.ImportId);

        public bool NeedsPolling => (Detail?.Waiting ?? 0) > 0 || (Import.AnyBusy);

        public async Task StartAsync()
        {
            Loading = true;
            try
            {
                Detail = await api.MusicPlaylistAsync(PlaylistId);
                Error = null;
            }
            catch (Exception e) { Error = Friendly.Message(e); }
            finally { Loading = false; }
            await RefreshImportAsync();
        }

        async Task RefreshImportAsync()
        {
            if (Detail?.ImportId == null) return;
            await Import.RefreshAsync();
            Notify(nameof(ImportInfo));
        }

        /// <summary>Every ~5 s while songs are on their way: new songs show up in their place, with no redraw when nothing changed.</summary>
        public async Task PollAsync()
        {
            if (!NeedsPolling || Busy) return;
            try
            {
                var fresh = await api.MusicPlaylistAsync(PlaylistId);
                if (fresh != null && Signature(fresh) != Signature(Detail)) Detail = fresh;
            }
            catch (Exception) { /* the next poll tries again */ }
            await RefreshImportAsync();
        }

        static string Signature(MusicPlaylistDetail d) =>
            d == null ? "" : d.Name + "|" + d.Waiting + "|" + d.ImportId + "|" + string.Join(",", d.Items.Select(i => i.ItemId));

        async Task<bool> Change(Func<Task<MusicPlaylistDetail>> call)
        {
            if (Busy) return false;
            Busy = true;
            try
            {
                var d = await call();
                if (d != null) Detail = d; else Detail = await api.MusicPlaylistAsync(PlaylistId);
                Error = null;
                return true;
            }
            catch (Exception e) { Error = Friendly.Message(e); return false; }
            finally { Busy = false; }
        }

        public async Task RenameAsync(string name)
        {
            name = (name ?? "").Trim();
            if (name.Length == 0 || name == Detail?.Name) return;
            await Change(() => api.RenameMusicPlaylistAsync(PlaylistId, name));
        }

        public Task RemoveAsync(string itemId) =>
            Change(async () => { await api.RemoveFromMusicPlaylistAsync(PlaylistId, itemId); return null; });

        /// <summary>Moves one entry up (-1) or down (+1).</summary>
        public Task MoveAsync(string itemId, int by)
        {
            var ids = Detail?.Items.Select(i => i.ItemId).ToList();
            if (ids == null) return Task.FromResult(false);
            var from = ids.IndexOf(itemId);
            var to = from + by;
            if (from < 0 || to < 0 || to >= ids.Count) return Task.FromResult(false);
            return Change(() => api.ReorderMusicPlaylistAsync(PlaylistId, MusicPlaylistLogic.Moved(ids, from, to)));
        }

        /// <summary>True when the playlist is gone.</summary>
        public async Task<bool> DeleteAsync()
        {
            try { await api.DeleteMusicPlaylistAsync(PlaylistId); return true; }
            catch (Exception e) { Error = Friendly.Message(e); return false; }
        }
    }

    /// <summary>"Add to playlist" from an album or a track: the profile's playlists, adding, or a new one.</summary>
    public sealed class AddToMusicPlaylistVm
    {
        readonly ApiClient api;
        public AddToMusicPlaylistVm(ApiClient api) => this.api = api ?? throw new ArgumentNullException(nameof(api));

        public async Task<List<TitlePlaylist>> LoadAsync()
        {
            try { return MusicPlaylistLogic.ForPicker(await api.MusicPlaylistsAsync()); }
            catch (Exception) { return new List<TitlePlaylist>(); }
        }

        /// <summary>Adds the tracks to a playlist, or makes a new one holding them. A plain sentence for the person: done, or what went wrong.</summary>
        public async Task<string> AddAsync(string playlistId, string newName, IList<string> trackIds)
        {
            if (trackIds == null || trackIds.Count == 0) return "There are no tracks to add.";
            try
            {
                if (playlistId != null)
                {
                    await api.AddToMusicPlaylistAsync(playlistId, trackIds);
                    return "Added to the playlist";
                }
                var name = (newName ?? "").Trim();
                if (name.Length == 0) return null;
                await api.CreateMusicPlaylistAsync(name, trackIds);
                return "Made \"" + name + "\"";
            }
            catch (Exception e) { return Friendly.Message(e); }
        }
    }
}
