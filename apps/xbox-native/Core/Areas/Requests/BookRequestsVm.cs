using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>Books on the Requests screen (BookRequestsVm in Android's BookRequestsUi.kt): Open Library search, audiobook or e-book requests, your requests.</summary>
    public sealed class BookRequestsVm : Observable
    {
        readonly ApiClient api;
        string kind = "audiobook";
        string query = "";
        RqBookSearch results;
        RequestSearchState state = RequestSearchState.Idle;
        string searchError;
        RqBookRequestList mine;
        string mineError;
        List<RqBookRequest> waiting = new List<RqBookRequest>();
        string pending;
        string error;
        int version;

        public BookRequestsVm(ApiClient api) { this.api = api ?? throw new ArgumentNullException(nameof(api)); }

        /// <summary>How long typing has to pause before a search starts (350 ms; tests use zero).</summary>
        public TimeSpan Debounce { get; set; } = TimeSpan.FromMilliseconds(350);

        /// <summary>audiobook or ebook.</summary>
        public string Kind { get => kind; private set => Set(ref kind, value); }
        public RqBookSearch Results { get => results; private set => Set(ref results, value); }
        public RequestSearchState State { get => state; private set => Set(ref state, value); }
        public string SearchError { get => searchError; private set => Set(ref searchError, value); }
        public RqBookRequestList Mine { get => mine; private set => Set(ref mine, value); }
        public string MineError { get => mineError; private set => Set(ref mineError, value); }
        public List<RqBookRequest> Waiting { get => waiting; private set => Set(ref waiting, value); }
        public string Pending { get => pending; private set => Set(ref pending, value); }
        public string Error { get => error; private set => Set(ref error, value); }
        /// <summary>What was requested in this visit: "audiobook-work" to its status.</summary>
        public Dictionary<string, string> Asked { get; } = new Dictionary<string, string>();

        public string Key(RqBookHit b) => Kind + "-" + b.Work;

        public string AskedStatus(RqBookHit b) => Asked.TryGetValue(Key(b), out var s) ? s : b.Requested;

        public string ButtonLabel(RqBookHit b) => Pending == Key(b) ? "Requesting…" : "Request " + RqLogic.BookKindLabel(Kind).ToLowerInvariant();

        public async Task RefreshAsync()
        {
            try
            {
                Mine = await api.RqBookRequestsAsync();
                MineError = null;
            }
            catch (Exception e) { MineError = Friendly.Message(e); return; }
            if (Mine != null && Mine.CanManage)
            {
                try { Waiting = (await api.RqBookRequestsAsync(true)).Requests.Where(r => r.Status == "pending").ToList(); }
                catch (Exception) { Waiting = new List<RqBookRequest>(); }
            }
            else Waiting = new List<RqBookRequest>();
        }

        /// <summary>Switches between audiobooks and e-books and searches again.</summary>
        public Task ChooseKindAsync(string k)
        {
            Kind = k;
            return OnQueryAsync(query, true);
        }

        public async Task OnQueryAsync(string text, bool immediate = false)
        {
            query = text ?? "";
            var ticket = ++version;
            var q = query.Trim();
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
                var found = await api.RqBookSearchAsync(q, Kind);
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

        public async Task RequestAsync(RqBookHit b)
        {
            if (Pending != null) return;
            var key = Key(b);
            Pending = key;
            Error = null;
            try
            {
                var r = await api.RqRequestBookAsync(Kind, b.Work);
                Asked[key] = r?.Status ?? "pending";
                Notify(nameof(Asked));
                await RefreshAsync();
            }
            catch (Exception e) { Error = Friendly.Message(e); }
            finally { Pending = null; }
        }

        public async Task ActAsync(RqBookRequest r, string action)
        {
            try { await api.RqBookRequestActionAsync(r.Id, action); }
            catch (Exception e) { Error = Friendly.Message(e); }
            await RefreshAsync();
        }
    }
}
