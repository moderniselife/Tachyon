using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    public enum Feel { None, Love, Avoid }

    public enum TasteStep { Welcome, Genres, Titles, Done }

    /// <summary>Asks whether this profile still needs the onboarding (TasteGateVm on Android).</summary>
    public static class TasteGate
    {
        /// <summary>True when the profile has neither finished nor skipped the taste set-up. A server that can't say answers false.</summary>
        public static async Task<bool> NeedsOnboardingAsync(ApiClient api)
        {
            try { return (await api.TasteAsync()).NeedsOnboarding; }
            catch (Exception) { return false; }
        }
    }

    /// <summary>
    /// The taste onboarding and "Your taste" (TasteVm in Android's TasteScreens.kt): pick genres (select once to love,
    /// again for "not for me", again to clear), then shows and movies, then save. Linking Plex, which Android offers
    /// between the welcome and the genres, is in Settings here.
    /// </summary>
    public sealed class TasteVm : Observable
    {
        /// <summary>How many genres and titles to ask for before carrying on.</summary>
        public const int MinGenres = 3;
        public const int MinTitles = 3;
        public const int DebounceMs = 300;

        readonly ApiClient api;
        readonly Func<int, CancellationToken, Task> delay;
        CancellationTokenSource candidatesCts;
        TasteStep step = TasteStep.Welcome;
        string kind = "show";
        string query = "";
        bool candidatesLoading = true;
        string candidatesError;
        bool saving;
        string error;
        IReadOnlyList<GenreOption> genres = new List<GenreOption>();

        public TasteVm(ApiClient api, Func<int, CancellationToken, Task> delay = null)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            this.delay = delay ?? ((ms, ct) => Task.Delay(ms, ct));
        }

        public TasteStep Step { get => step; set => Set(ref step, value); }
        public IReadOnlyList<GenreOption> Genres { get => genres; private set => Set(ref genres, value); }

        /// <summary>Genre id to how the person feels about it.</summary>
        public Dictionary<string, Feel> Feelings { get; } = new Dictionary<string, Feel>();
        public ObservableCollection<TitleCard> Picked { get; } = new ObservableCollection<TitleCard>();
        public ObservableCollection<TitleCard> Candidates { get; } = new ObservableCollection<TitleCard>();

        /// <summary>"show" or "movie".</summary>
        public string Kind { get => kind; private set => Set(ref kind, value); }
        public string Query { get => query; private set => Set(ref query, value); }
        public bool CandidatesLoading { get => candidatesLoading; private set => Set(ref candidatesLoading, value); }
        public string CandidatesError { get => candidatesError; private set => Set(ref candidatesError, value); }
        public bool Saving { get => saving; private set => Set(ref saving, value); }
        public string Error { get => error; set => Set(ref error, value); }

        public int Loved => Feelings.Values.Count(f => f == Feel.Love);
        public int Avoided => Feelings.Values.Count(f => f == Feel.Avoid);
        public bool CanContinueFromGenres => Loved >= MinGenres;
        public bool CanFinish => Picked.Count >= MinTitles && !Saving;

        public Feel FeelAbout(string genreId) => Feelings.TryGetValue(genreId, out var f) ? f : Feel.None;
        public bool IsPicked(string titleId) => Picked.Any(p => p.Id == titleId);

        /// <summary>Loads the genres, what was picked before, and the first titles to pick from. When editing, starts at the genres.</summary>
        public async Task StartAsync(bool editing)
        {
            if (editing) Step = TasteStep.Genres;
            try { Genres = await api.TasteGenresAsync(); }
            catch (Exception) { /* the page shows a spinner until they arrive; retried by Back and in again */ }
            try
            {
                var t = await api.TasteAsync();
                foreach (var id in t.Genres.Love) Feelings[id] = Feel.Love;
                foreach (var id in t.Genres.Avoid) Feelings[id] = Feel.Avoid;
                foreach (var c in t.Titles) if (!IsPicked(c.Id)) Picked.Add(c);
                RaiseSummary();
            }
            catch (Exception) { /* nothing picked before */ }
            await LoadCandidatesAsync(false);
        }

        void RaiseSummary()
        {
            // Loved, Avoided and the can-continue flags are computed from the picks: tell the page they may have changed
            Set(ref summaryTick, summaryTick + 1, nameof(Loved));
            Set(ref summaryTick, summaryTick + 1, nameof(Avoided));
            Set(ref summaryTick, summaryTick + 1, nameof(CanContinueFromGenres));
            Set(ref summaryTick, summaryTick + 1, nameof(CanFinish));
        }
        int summaryTick;

        /// <summary>Select once to love a genre, again for "not for me", again to clear it.</summary>
        public void Tap(string genreId)
        {
            switch (FeelAbout(genreId))
            {
                case Feel.None: Feelings[genreId] = Feel.Love; break;
                case Feel.Love: Feelings[genreId] = Feel.Avoid; break;
                default: Feelings.Remove(genreId); break;
            }
            RaiseSummary();
        }

        public void Toggle(TitleCard c)
        {
            var at = Picked.ToList().FindIndex(p => p.Id == c.Id);
            if (at >= 0) Picked.RemoveAt(at); else Picked.Add(c);
            RaiseSummary();
        }

        public Task ChooseKindAsync(string k)
        {
            Kind = k;
            return LoadCandidatesAsync(false);
        }

        public Task OnQueryAsync(string q)
        {
            Query = q ?? "";
            return LoadCandidatesAsync(true);
        }

        async Task LoadCandidatesAsync(bool debounce)
        {
            candidatesCts?.Cancel();
            var cts = candidatesCts = new CancellationTokenSource();
            var ct = cts.Token;
            try
            {
                if (debounce) await delay(DebounceMs, ct);
                if (ct.IsCancellationRequested) return;
                CandidatesLoading = true;
                CandidatesError = null;
                var found = await api.TasteCandidatesAsync(Kind, Query, ct);
                if (ct.IsCancellationRequested) return;
                Candidates.Clear();
                foreach (var c in found) Candidates.Add(c);
                CandidatesLoading = false;
            }
            catch (OperationCanceledException) { }
            catch (Exception e) when (!ct.IsCancellationRequested)
            {
                CandidatesError = Friendly.Message(e);
                CandidatesLoading = false;
            }
        }

        public Task RetryCandidatesAsync() => LoadCandidatesAsync(false);

        /// <summary>"Skip for now": remembers that this profile skipped, so it isn't asked again.</summary>
        public async Task SkipAsync()
        {
            try { await api.SaveTasteAsync(new TasteUpdate { Skip = true }); }
            catch (Exception) { /* leaving is not blocked by a failed save */ }
        }

        /// <summary>Saves the genres and titles; on success moves to <see cref="TasteStep.Done"/>.</summary>
        public async Task FinishAsync()
        {
            if (Saving) return;
            Saving = true;
            Error = null;
            RaiseSummary();
            try
            {
                var picks = new GenrePicks
                {
                    Love = Feelings.Where(f => f.Value == Feel.Love).Select(f => f.Key).ToList(),
                    Avoid = Feelings.Where(f => f.Value == Feel.Avoid).Select(f => f.Key).ToList(),
                };
                await api.SaveTasteAsync(new TasteUpdate { Genres = picks, Titles = Picked.Select(p => p.Id).ToList(), Done = true });
                Step = TasteStep.Done;
            }
            catch (Exception e)
            {
                Error = Friendly.Message(e);
            }
            finally
            {
                Saving = false;
                RaiseSummary();
            }
        }
    }
}
