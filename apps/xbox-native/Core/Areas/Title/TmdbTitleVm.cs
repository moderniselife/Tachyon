using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>
    /// The full page for a title the library doesn't have (Android's TmdbTitleVm): what TMDB knows, and what can be
    /// requested. Listens for PropertyChanged ("Detail", "State", "Busy", "Message", "Report").
    /// </summary>
    public sealed class TmdbTitleVm : Observable
    {
        readonly ApiClient api;
        TmdbTitle detail;
        string detailError;
        bool loading = true;
        TitleRequestsStatus status;
        string requestedBy, requestStatus, created, busy, message;
        TitleMissingReport report;
        bool onList;
        int version;

        public TmdbTitleVm(ApiClient api, string mediaType, long tmdbId)
        {
            this.api = api;
            MediaType = mediaType;
            TmdbId = tmdbId;
        }

        public string MediaType { get; }
        public long TmdbId { get; }

        public TmdbTitle Detail { get => detail; private set => Set(ref detail, value); }
        public bool Loading { get => loading; private set => Set(ref loading, value); }
        public string DetailError { get => detailError; private set => Set(ref detailError, value); }
        /// <summary>Whether requests are on and this profile may make them; null until known.</summary>
        public TitleRequestsStatus Status { get => status; private set => Set(ref status, value); }
        /// <summary>The real status of the open request ("pending", "searching", "sent"...), for the words on the page.</summary>
        public string RequestStatus { get => requestStatus; private set => Set(ref requestStatus, value); }
        public string RequestedBy { get => requestedBy; private set => Set(ref requestedBy, value); }
        /// <summary>A show's seasons with their episodes, and which are asked for already.</summary>
        public TitleMissingReport Report { get => report; private set => Set(ref report, value); }
        public bool OnList { get => onList; private set => Set(ref onList, value); }
        /// <summary>What Request just answered ("watching": someone else had asked, so it went on the list).</summary>
        public string Created { get => created; private set => Set(ref created, value); }
        /// <summary>What is being requested right now: "all", "list", "S2" or "S2E3"; null when idle.</summary>
        public string Busy { get => busy; private set => Set(ref busy, value); }
        public string Message { get => message; set => Set(ref message, value); }
        public List<int> RequestedSeasons { get; } = new List<int>();
        public List<TitleEpisodeRef> RequestedEpisodes { get; } = new List<TitleEpisodeRef>();
        /// <summary>Changes whenever a season or episode request went in ("Requests").</summary>
        public int RequestsVersion { get => version; private set => Set(ref version, value, "Requests"); }

        public bool CanRequest => Status != null && Status.Enabled && Status.CanRequest;

        public TmdbRequestState State => Detail == null
            ? TmdbRequestState.Of(MediaType, null, false)
            : TmdbRequestState.Of(MediaType, RequestedBy, OnList, Created, RequestStatus);

        /// <summary>The whole title is asked for (by anyone), so every season and episode is.</summary>
        public bool WholeRequested => Created != null || RequestedBy != null;

        public bool SeasonRequested(int n) => WholeRequested || RequestedSeasons.Contains(n) || (Report?.IsRequested(n) ?? false);

        public bool EpisodeRequested(int season, int episode) =>
            SeasonRequested(season) || RequestedEpisodes.Contains(new TitleEpisodeRef(season, episode)) || (Report?.IsEpisodeRequested(season, episode) ?? false);

        public async Task LoadAsync()
        {
            if (Detail == null) { Loading = true; DetailError = null; }
            TmdbTitle t;
            try { t = await api.TmdbTitleAsync(MediaType, TmdbId); }
            catch (Exception e)
            {
                if (Detail == null) DetailError = Friendly.Message(e);
                Loading = false;
                return;
            }
            if (t == null) { DetailError = "The server doesn't have that."; Loading = false; return; }
            DetailError = null;
            Detail = t;
            Loading = false;
            // the library has it after all: the page opens that instead, no need to ask about requests
            if (t.TitleId == null) await LoadRequestsAsync(t);
        }

        async Task LoadRequestsAsync(TmdbTitle t)
        {
            TitleRequestsStatus s = null;
            try { s = await api.TitleRequestsStatusAsync(); } catch (Exception) { }
            Status = s;
            try
            {
                var open = await api.TmdbRequestsForAsync(MediaType, TmdbId);
                RequestedBy = TitleLogic.RequestedBy(open.Items, t.IsShow);
                RequestStatus = TitleLogic.RequestStatus(open.Items, t.IsShow);
            }
            catch (Exception) { }
            try { var wanted = await api.TmdbWantedAsync(); OnList = wanted.Any(w => w.MediaType == MediaType && w.TmdbId == TmdbId); }
            catch (Exception) { }
            if (t.IsShow && s != null && s.Enabled && s.CanRequest)
            {
                try { Report = await api.TmdbShowSeasonsAsync(TmdbId); } catch (Exception) { }
            }
            // the state words depend on all of the above
            Set(ref version, version + 1, "State");
        }

        async Task AskAsync(string key, IEnumerable<int> seasons, IEnumerable<TitleEpisodeRef> episodes, Action<string> done)
        {
            if (Busy != null) return;
            Busy = key;
            Message = null;
            try { var r = await api.TitleCreateRequestAsync(MediaType, TmdbId, seasons, episodes); done(r?.Status ?? ""); }
            catch (Exception e) { Message = Friendly.Message(e); }
            Busy = null;
        }

        /// <summary>The whole title: the film, or every season. Someone else's earlier request only puts it on My List.</summary>
        public async Task RequestAllAsync()
        {
            if (RequestedBy == "others") { await SetListAsync(true); return; }
            await AskAsync("all", null, null, status => { Created = status; Set(ref version, version + 1, "State"); });
        }

        public Task RequestSeasonAsync(int n) =>
            AskAsync("S" + n, new[] { n }, null, s => { RequestedSeasons.Add(n); RequestsVersion++; });

        public Task RequestEpisodeAsync(int season, int episode)
        {
            var r = new TitleEpisodeRef(season, episode);
            return AskAsync("S" + season + "E" + episode, null, new[] { r }, s => { RequestedEpisodes.Add(r); RequestsVersion++; });
        }

        public async Task SetListAsync(bool on)
        {
            var t = Detail;
            if (t == null || Busy != null) return;
            Busy = "list";
            try
            {
                await api.TmdbSetWantedAsync(MediaType, TmdbId, t.Title, t.Year, t.Poster, on);
                OnList = on;
                Set(ref version, version + 1, "State");
            }
            catch (Exception e) { Message = Friendly.Message(e) ?? "Your list didn't change."; }
            Busy = null;
        }

        /// <summary>The key of a trailer to play, or null (with a message) when there is none.</summary>
        public async Task<string> TrailerKeyAsync()
        {
            var t = Detail;
            if (t == null) return null;
            var known = (t.Trailers.FirstOrDefault(x => x.Type == "Trailer") ?? t.Trailers.FirstOrDefault())?.Key;
            if (!string.IsNullOrEmpty(known)) return known;
            try
            {
                var key = await api.TmdbTrailerKeyAsync(MediaType, TmdbId);
                if (!string.IsNullOrEmpty(key)) return key;
            }
            catch (Exception) { }
            Message = "There's no trailer for this one.";
            return null;
        }
    }
}
