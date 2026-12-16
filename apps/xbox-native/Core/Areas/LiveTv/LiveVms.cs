using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.Linq;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>
    /// The channel list: a page at a time (a server can have 20,000), searched by name or number, narrowed to a network,
    /// with what is on now and next (ChannelsVm in Android's Vms2.kt). Items are only ever added, or all cleared.
    /// </summary>
    public sealed class LiveChannelsVm : Observable
    {
        /// <summary>Load the next page when the card shown is within this many of the end.</summary>
        public const int PrefetchAhead = 10;
        /// <summary>The most channels one refresh of now and next asks for.</summary>
        public const int MaxRefresh = 1000;

        readonly ApiClient api;
        int version;
        bool loading, loadingMore;
        string error, query = "", network, notice;
        int total;
        IReadOnlyList<LiveNetwork> networks = new List<LiveNetwork>();

        public LiveChannelsVm(ApiClient api) => this.api = api ?? throw new ArgumentNullException(nameof(api));

        public ObservableCollection<Channel> Items { get; } = new ObservableCollection<Channel>();

        public string Query { get => query; private set => Set(ref query, value); }
        public string Network { get => network; private set => Set(ref network, value); }
        public IReadOnlyList<LiveNetwork> Networks { get => networks; private set => Set(ref networks, value); }
        public int Total { get => total; private set => Set(ref total, value); }
        public bool Loading { get => loading; private set => Set(ref loading, value); }
        public bool LoadingMore { get => loadingMore; private set => Set(ref loadingMore, value); }
        /// <summary>A plain sentence when the list could not be loaded; null otherwise.</summary>
        public string Error { get => error; private set => Set(ref error, value); }
        /// <summary>A short message about the last favourite change that failed; null otherwise.</summary>
        public string Notice { get => notice; private set => Set(ref notice, value); }

        public bool HasMore => Items.Count < Total;
        public bool IsEmpty => Items.Count == 0 && !Loading && Error == null;

        /// <summary>Raised after <see cref="RefreshAsync"/> or a favourite change updated channels already in <see cref="Items"/>.</summary>
        public event Action ChannelsUpdated;

        public async Task StartAsync()
        {
            var _ = LoadNetworksAsync();
            await ReloadAsync();
        }

        async Task LoadNetworksAsync()
        {
            try { Networks = await api.LiveNetworksAsync(); }
            catch (Exception) { /* the chips are a nicety */ }
        }

        public Task SetQueryAsync(string q)
        {
            q = q ?? "";
            if (q == Query) return Task.CompletedTask;
            Query = q;
            return ReloadAsync();
        }

        public Task ChooseNetworkAsync(string id)
        {
            if (id == Network) return Task.CompletedTask;
            Network = id;
            return ReloadAsync();
        }

        /// <summary>Starts again from the first page (also the "Try again" after an error).</summary>
        public async Task ReloadAsync()
        {
            var mine = ++version;
            Loading = true;
            Error = null;
            LoadingMore = false;
            try
            {
                var page = await api.LiveChannelsAsync(Query, Network, 0, ApiClient.LiveChannelPage);
                if (mine != version) return;
                Items.Clear();
                foreach (var c in page.Items) Items.Add(c);
                Total = page.Total ?? page.Items.Count;
            }
            catch (Exception e)
            {
                if (mine != version) return;
                Items.Clear();
                Total = 0;
                Error = Friendly.Message(e);
            }
            finally
            {
                if (mine == version) Loading = false;
            }
        }

        public bool NeedsMore(int index) => HasMore && !Loading && !LoadingMore && Items.Count > 0 && index >= Items.Count - PrefetchAhead;

        public async Task LoadMoreAsync()
        {
            if (LoadingMore || Loading || !HasMore) return;
            var mine = version;
            LoadingMore = true;
            try
            {
                var page = await api.LiveChannelsAsync(Query, Network, Items.Count, ApiClient.LiveChannelPage);
                if (mine != version) return;
                var seen = new HashSet<string>(Items.Select(c => c.Id));
                foreach (var c in page.Items) if (seen.Add(c.Id)) Items.Add(c);
                // an empty page means the end, whatever the total said
                Total = page.Items.Count == 0 ? Items.Count : (page.Total ?? Total);
            }
            catch (Exception)
            {
                // the list stays as it is; scrolling to the end again tries once more
            }
            finally
            {
                if (mine == version) LoadingMore = false;
            }
        }

        /// <summary>Fresh now and next for the channels already loaded (the list stays where it is; a failed refresh changes nothing).</summary>
        public async Task RefreshAsync()
        {
            if (Loading || Items.Count == 0) return;
            var mine = version;
            try
            {
                var limit = Math.Max(ApiClient.LiveChannelPage, Math.Min(MaxRefresh, Items.Count));
                var page = await api.LiveChannelsAsync(Query, Network, 0, limit);
                if (mine != version) return;
                var byId = Items.ToDictionary(c => c.Id, c => c);
                foreach (var fresh in page.Items)
                {
                    Channel have;
                    if (!byId.TryGetValue(fresh.Id, out have)) continue;
                    have.Now = fresh.Now;
                    have.Next = fresh.Next;
                    have.Favourite = fresh.Favourite;
                }
                ChannelsUpdated?.Invoke();
            }
            catch (Exception)
            {
                // keep what is on screen
            }
        }

        public async Task ToggleFavouriteAsync(Channel c)
        {
            Notice = null;
            try
            {
                await api.SetChannelFavouriteAsync(c.Id, !c.Favourite);
                c.Favourite = !c.Favourite;
                ChannelsUpdated?.Invoke();
            }
            catch (Exception)
            {
                Notice = "Could not change that favourite. Try again.";
            }
        }
    }

    /// <summary>
    /// The guide grid: channels a page at a time with what is on in a six hour window around now (GuideVm in Android's Vms2.kt).
    /// A channel joins <see cref="Channels"/> together with its programmes, so a row is never shown empty and then filled.
    /// </summary>
    public sealed class LiveGuideVm : Observable
    {
        public const int PrefetchAhead = 10;

        readonly ApiClient api;
        readonly Func<long> now;
        readonly Dictionary<string, List<GuideCell>> cells = new Dictionary<string, List<GuideCell>>();
        int version, total;
        bool loading, loadingMore;
        string error;
        GuideLayout layout;

        public LiveGuideVm(ApiClient api, Func<long> nowMs = null)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            now = nowMs ?? (() => DateTimeOffset.UtcNow.ToUnixTimeMilliseconds());
            layout = GuideLayout.Around(now());
        }

        public ObservableCollection<Channel> Channels { get; } = new ObservableCollection<Channel>();

        public GuideLayout Layout { get => layout; private set => Set(ref layout, value); }
        public bool Loading { get => loading; private set => Set(ref loading, value); }
        public string Error { get => error; private set => Set(ref error, value); }
        public bool HasMore => Channels.Count < total;
        public bool IsEmpty => Channels.Count == 0 && !Loading && Error == null;

        /// <summary>The programme cells of one channel's row (empty when the guide has nothing for it).</summary>
        public IReadOnlyList<GuideCell> CellsFor(string channelId)
        {
            List<GuideCell> list;
            return cells.TryGetValue(channelId, out list) ? list : new List<GuideCell>();
        }

        /// <summary>Loads (or reloads, with the window moved to now) the first page of channels and their guide.</summary>
        public async Task RefreshAsync()
        {
            var mine = ++version;
            Loading = true;
            Error = null;
            loadingMore = false;
            var l = GuideLayout.Around(now());
            try
            {
                var page = await api.LiveChannelsAsync(offset: 0, limit: ApiClient.LiveChannelPage, nowNext: false);
                var guide = page.Items.Count == 0 ? new Guide() : await GuideFor(l, page.Items);
                if (mine != version) return;
                cells.Clear();
                Channels.Clear();
                Layout = l;
                total = page.Total ?? page.Items.Count;
                Add(page.Items, guide, l);
            }
            catch (Exception e)
            {
                if (mine != version) return;
                Error = Friendly.Message(e);
            }
            finally
            {
                if (mine == version) Loading = false;
            }
        }

        public bool NeedsMore(int index) => HasMore && !Loading && !loadingMore && Channels.Count > 0 && index >= Channels.Count - PrefetchAhead;

        /// <summary>The next page of channels, and their guide.</summary>
        public async Task LoadMoreAsync()
        {
            if (loadingMore || Loading || !HasMore) return;
            var mine = version;
            var l = Layout;
            loadingMore = true;
            try
            {
                var page = await api.LiveChannelsAsync(offset: Channels.Count, limit: ApiClient.LiveChannelPage, nowNext: false);
                var have = new HashSet<string>(Channels.Select(c => c.Id));
                var fresh = page.Items.Where(c => !have.Contains(c.Id)).ToList();
                var guide = fresh.Count == 0 ? new Guide() : await GuideFor(l, fresh);
                if (mine != version) return;
                total = page.Items.Count == 0 ? Channels.Count : (page.Total ?? total);
                Add(fresh, guide, l);
            }
            catch (Exception)
            {
                // the rows shown stay; reaching the end again tries once more
            }
            finally
            {
                if (mine == version) loadingMore = false;
            }
        }

        Task<Guide> GuideFor(GuideLayout l, IEnumerable<Channel> channels) =>
            api.LiveGuideAsync(DateTimeOffset.FromUnixTimeMilliseconds(l.StartMs), DateTimeOffset.FromUnixTimeMilliseconds(l.EndMs), channels.Select(c => c.Id));

        void Add(IEnumerable<Channel> channels, Guide guide, GuideLayout l)
        {
            var byChannel = new Dictionary<string, List<Programme>>();
            foreach (var g in guide.Channels) byChannel[g.ChannelId] = g.Programmes;
            foreach (var c in channels)
            {
                List<Programme> programmes;
                cells[c.Id] = l.Cells(byChannel.TryGetValue(c.Id, out programmes) ? programmes : null);
                Channels.Add(c);
            }
        }
    }
}
