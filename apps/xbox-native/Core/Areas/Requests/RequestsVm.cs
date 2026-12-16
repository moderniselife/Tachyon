using System;
using System.Collections.Generic;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    public enum RequestSearchState { Idle, Loading, Done, Failed }

    /// <summary>
    /// The Requests screen (RequestsVm in Android's RequestsScreen.kt): find a film or series by name, ask for it,
    /// and see how this account's requests are doing. Opened from Search's "Request it" with the text typed there.
    /// Films and series only: music and book requests belong to Music and Books.
    /// </summary>
    public sealed class RequestsVm : Observable
    {
        readonly ApiClient api;
        TitleRequestsStatus status;
        string query;
        List<OutsideHit> results;
        RequestSearchState state = RequestSearchState.Idle;
        string searchError;
        List<MediaRequest> mine;
        string mineError;
        string pending;
        string error;
        int version;

        public RequestsVm(ApiClient api, string initialQuery = null)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            query = initialQuery ?? "";
        }

        /// <summary>How long typing has to pause before a search starts (300 ms; tests use zero).</summary>
        public TimeSpan Debounce { get; set; } = TimeSpan.FromMilliseconds(300);

        public TitleRequestsStatus Status { get => status; private set => Set(ref status, value); }
        public string Query { get => query; private set => Set(ref query, value); }
        public List<OutsideHit> Results { get => results; private set => Set(ref results, value); }
        public RequestSearchState State { get => state; private set => Set(ref state, value); }
        public string SearchError { get => searchError; private set => Set(ref searchError, value); }
        /// <summary>This account's requests; null until loaded.</summary>
        public List<MediaRequest> Mine { get => mine; private set => Set(ref mine, value); }
        public string MineError { get => mineError; private set => Set(ref mineError, value); }
        /// <summary>The key ("movie-603") of the hit being requested right now, or null.</summary>
        public string Pending { get => pending; private set => Set(ref pending, value); }
        public string Error { get => error; private set => Set(ref error, value); }
        /// <summary>Hits requested in this visit, by <see cref="RequestLogic.Key"/>.</summary>
        public HashSet<string> Requested { get; } = new HashSet<string>();

        /// <summary>The server's answer about requests is in and says they are off.</summary>
        public bool Off => Status != null && !RequestLogic.Visible(Status);
        public bool CanRequest => Status != null && Status.CanRequest;

        public async Task StartAsync()
        {
            var statusTask = LoadStatusAsync();
            var mineTask = RefreshMineAsync();
            if ((Query ?? "").Trim().Length >= 2) await SearchNowAsync(Query.Trim(), ++version);
            await Task.WhenAll(statusTask, mineTask);
        }

        async Task LoadStatusAsync()
        {
            try { Status = await api.TitleRequestsStatusAsync(); }
            catch (Exception) { Status = new TitleRequestsStatus(); }
        }

        public async Task RefreshMineAsync()
        {
            try
            {
                Mine = await api.MyRequestsAsync();
                MineError = null;
            }
            catch (Exception e) { MineError = Friendly.Message(e); }
        }

        /// <summary>The text changed. Searches once typing pauses (or at once with <paramref name="immediate"/>); under two letters clears the results.</summary>
        public async Task OnQueryAsync(string text, bool immediate = false)
        {
            Query = text ?? "";
            var ticket = ++version;
            var q = Query.Trim();
            if (q.Length < 2)
            {
                Results = null;
                State = RequestSearchState.Idle;
                SearchError = null;
                return;
            }
            if (!immediate && Debounce > TimeSpan.Zero) await Task.Delay(Debounce);
            if (ticket != version) return; // typed on: that search owns the results now
            await SearchNowAsync(q, ticket);
        }

        async Task SearchNowAsync(string q, int ticket)
        {
            State = RequestSearchState.Loading;
            try
            {
                var hits = await api.SearchOutsideAsync(q);
                if (ticket != version) return;
                Results = hits;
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

        /// <summary>Asks for a film, or all of a show. One request at a time.</summary>
        public async Task RequestAsync(OutsideHit hit)
        {
            if (Pending != null) return;
            var key = RequestLogic.Key(hit);
            Pending = key;
            Error = null;
            try
            {
                await api.TitleCreateRequestAsync(hit.MediaType, hit.TmdbId);
                Requested.Add(key);
                await RefreshMineAsync();
            }
            catch (Exception e) { Error = Friendly.Message(e); }
            finally { Pending = null; }
        }

        /// <summary>Takes a request back, then reloads the list.</summary>
        public async Task CancelAsync(MediaRequest r)
        {
            try { await api.CancelRequestAsync(r.Id); }
            catch (Exception e) { Error = Friendly.Message(e); }
            await RefreshMineAsync();
        }

        /// <summary>What a search hit's button says: null when it can't be requested (it is here, or already asked for).</summary>
        public string ButtonLabel(OutsideHit h)
        {
            if (!CanRequest || !RequestLogic.CanRequest(h, true) || Requested.Contains(RequestLogic.Key(h))) return null;
            return Pending == RequestLogic.Key(h) ? "Requesting…" : RequestLogic.RequestLabel(h);
        }

        /// <summary>The words that replace the button on a hit that is here or already asked for: null when it can still be requested.</summary>
        public string DoneLabel(OutsideHit h)
        {
            if (h.TitleId != null) return null; // it has its own "Watch now"
            if (Requested.Contains(RequestLogic.Key(h))) return "Requested";
            return h.Status != "none" ? RequestLogic.StatusLabel(h.Status) : null;
        }
    }
}
