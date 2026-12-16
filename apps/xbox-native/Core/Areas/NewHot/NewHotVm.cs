using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    public enum NewHotTab { ForYou, Top10, ComingSoon, Requested }

    /// <summary>
    /// New &amp; Hot (NewHotVm in Android's NewHot.kt): the country's charts, the For you / Coming soon page for the
    /// chosen chip, and this account's requests. The country sets all of them; the tab sets how far ahead Coming looks.
    /// </summary>
    public sealed class NewHotVm : Observable
    {
        readonly ApiClient api;
        ChartsResponse charts;
        string chartsError;
        bool chartsLoading = true;
        NewHotData forYou;
        string forYouError;
        bool forYouLoading = true;
        List<MediaRequest> requests;
        string region;
        string chip = "all";
        int days = NewHotLogic.ForYouDays;
        NewHotTab tab = NewHotTab.ForYou;
        int forYouVersion;

        public NewHotVm(ApiClient api) => this.api = api ?? throw new ArgumentNullException(nameof(api));

        public ChartsResponse Charts { get => charts; private set => Set(ref charts, value); }
        public string ChartsError { get => chartsError; private set => Set(ref chartsError, value); }
        public bool ChartsLoading { get => chartsLoading; private set => Set(ref chartsLoading, value); }
        public NewHotData ForYou { get => forYou; private set => Set(ref forYou, value); }
        public string ForYouError { get => forYouError; private set => Set(ref forYouError, value); }
        public bool ForYouLoading { get => forYouLoading; private set => Set(ref forYouLoading, value); }
        /// <summary>This account's requests; null until loaded, or when the server has no requests (the Requested tab is then hidden).</summary>
        public List<MediaRequest> Requests { get => requests; private set => Set(ref requests, value); }
        public string Region { get => region; private set => Set(ref region, value); }
        public string Chip { get => chip; private set => Set(ref chip, value); }
        public int Days { get => days; private set => Set(ref days, value); }
        public NewHotTab Tab { get => tab; private set => Set(ref tab, value); }

        public bool RequestsOn => requests != null;

        /// <summary>The tabs the screen offers, in order.</summary>
        public IReadOnlyList<NewHotTab> Tabs => RequestsOn
            ? new[] { NewHotTab.ForYou, NewHotTab.Top10, NewHotTab.ComingSoon, NewHotTab.Requested }
            : new[] { NewHotTab.ForYou, NewHotTab.Top10, NewHotTab.ComingSoon };

        public static string TabLabel(NewHotTab t)
        {
            switch (t)
            {
                case NewHotTab.ForYou: return "For you";
                case NewHotTab.Top10: return "Top 10";
                case NewHotTab.ComingSoon: return "Coming soon";
                default: return "Requested";
            }
        }

        /// <summary>Loads the three things the screen shows, side by side.</summary>
        public Task StartAsync() => RefreshAsync();

        public Task RefreshAsync() => Task.WhenAll(LoadChartsAsync(), LoadRequestsAsync(), LoadForYouAsync());

        async Task LoadChartsAsync()
        {
            var r = Region;
            ChartsLoading = true;
            try
            {
                Charts = await api.ChartsPageAsync(r);
                ChartsError = null;
            }
            catch (Exception e) { ChartsError = Friendly.Message(e); }
            finally { ChartsLoading = false; }
        }

        async Task LoadRequestsAsync()
        {
            try { Requests = await api.MyRequestsAsync(); }
            catch (Exception) { Requests = null; } // requests off on this server: the tab stays away
        }

        async Task LoadForYouAsync()
        {
            var c = Chip; var r = Region; var d = Days;
            var mine = ++forYouVersion;
            ForYouLoading = true;
            try
            {
                var data = await api.NewHotAsync(c, r, d);
                if (mine != forYouVersion) return; // a newer choice owns the page now
                ForYou = data;
                ForYouError = null;
            }
            catch (Exception e)
            {
                if (mine != forYouVersion) return;
                ForYouError = Friendly.Message(e);
            }
            finally { if (mine == forYouVersion) ForYouLoading = false; }
        }

        public Task PickRegionAsync(string code)
        {
            Region = code;
            return RefreshAsync();
        }

        public Task PickChipAsync(string id)
        {
            if (id == Chip) return Task.CompletedTask;
            Chip = id;
            return LoadForYouAsync();
        }

        /// <summary>Changes the tab. For you looks a week ahead and Coming soon two months; a change of reach reloads.</summary>
        public Task ShowAsync(NewHotTab t)
        {
            Tab = t;
            if (t == NewHotTab.ForYou) return PickDaysAsync(NewHotLogic.ForYouDays);
            if (t == NewHotTab.ComingSoon) return PickDaysAsync(NewHotLogic.ComingSoonDays);
            return Task.CompletedTask;
        }

        Task PickDaysAsync(int d)
        {
            if (d == Days && ForYou != null) return Task.CompletedTask;
            Days = d;
            return LoadForYouAsync();
        }

        /// <summary>Remind me (My List) or Request, from Coming. True when it worked.</summary>
        public async Task<bool> ActAsync(NewHotComing item)
        {
            try
            {
                if (item.Action == "remind" && item.TitleId != null) await api.TitleSetWatchlistAsync(item.TitleId, true);
                else if (item.Action == "request" && item.TmdbId != null) await api.TitleCreateRequestAsync(item.MediaType, item.TmdbId.Value);
                else return false;
                return true;
            }
            catch (Exception) { return false; }
        }
    }
}
