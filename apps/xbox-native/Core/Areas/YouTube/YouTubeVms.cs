using System;
using System.Collections.Generic;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>
    /// The YouTube section: home (Continue watching, Subscriptions, Recommended), one of the account's feeds, or a search
    /// (YouTubeVm in Android's ui/YouTube.kt).
    /// </summary>
    public sealed class YouTubeVm : Observable
    {
        readonly ApiClient api;
        YouTubeStatus status;
        YouTubeHome home;
        List<YouTubeItem> list;
        YouTubeFeed feed;
        string query = "";
        bool loading = true;
        string error;
        int version;

        public YouTubeVm(ApiClient api) => this.api = api ?? throw new ArgumentNullException(nameof(api));

        /// <summary>Null until asked.</summary>
        public YouTubeStatus Status { get => status; private set => Set(ref status, value); }
        public YouTubeHome Home { get => home; private set => Set(ref home, value); }
        /// <summary>What a feed or a search found.</summary>
        public List<YouTubeItem> List { get => list; private set => Set(ref list, value); }
        /// <summary>Null is home.</summary>
        public YouTubeFeed Feed { get => feed; private set => Set(ref feed, value); }
        public string Query { get => query; private set => Set(ref query, value); }
        public bool Loading { get => loading; private set => Set(ref loading, value); }
        /// <summary>A plain sentence when the last load failed; null otherwise.</summary>
        public string Error { get => error; private set => Set(ref error, value); }

        public bool ShowingHome => string.IsNullOrWhiteSpace(Query) && Feed == null;

        /// <summary>Asks whether YouTube works, then loads what the current view shows.</summary>
        public async Task StartAsync()
        {
            Loading = true;
            Error = null;
            try { Status = await api.YouTubeStatusAsync(); }
            catch (Exception) { Status = new YouTubeStatus(); }
            await LoadAsync();
        }

        public Task ShowAsync(YouTubeFeed f)
        {
            Feed = f;
            Query = "";
            return LoadAsync();
        }

        public Task SearchAsync(string q)
        {
            Query = (q ?? "").Trim();
            if (Query.Length > 0) Feed = null;
            return LoadAsync();
        }

        async Task LoadAsync()
        {
            if (Status == null || !Status.Available) { Loading = false; return; }
            var mine = ++version;
            Loading = true;
            Error = null;
            try
            {
                if (!string.IsNullOrWhiteSpace(Query)) { var r = await api.YouTubeSearchAsync(Query); if (mine == version) List = r; }
                else if (Feed != null) { var r = await api.YouTubeFeedAsync(Feed); if (mine == version) List = r; }
                else { var r = await api.YouTubeHomeAsync(); if (mine == version) Home = r; }
            }
            catch (Exception e) { if (mine == version) Error = Friendly.Message(e); }
            finally { if (mine == version) Loading = false; }
        }

        /// <summary>The feed chips: Home, then the account's feeds when someone is signed in.</summary>
        public bool HasFeeds => Status != null && !string.IsNullOrEmpty(Status.Account);

        /// <summary>The words when YouTube cannot be used yet, or null when it can.</summary>
        public string Unavailable
        {
            get
            {
                if (Status == null || Status.Available) return null;
                if (Status.Restricted) return "YouTube isn't available on this profile.";
                return "Sign in to YouTube to watch it here with your own subscriptions, Watch later and history.";
            }
        }
    }

    /// <summary>One channel's videos.</summary>
    public sealed class YouTubeChannelVm : Observable
    {
        readonly ApiClient api;
        YouTubeChannelPage page;
        bool loading = true;
        string error;

        public YouTubeChannelVm(ApiClient api, string id)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            Id = id;
        }

        public string Id { get; }
        public YouTubeChannelPage Page { get => page; private set => Set(ref page, value); }
        public bool Loading { get => loading; private set => Set(ref loading, value); }
        public string Error { get => error; private set => Set(ref error, value); }

        public string Name => Page?.Channel?.Name is string n && n.Length > 0 ? n : (Page?.Title ?? "Channel");

        public async Task StartAsync()
        {
            Loading = true;
            Error = null;
            try { Page = await api.YouTubeChannelAsync(Id); }
            catch (Exception e) { Error = Friendly.Message(e); }
            finally { Loading = false; }
        }
    }

    /// <summary>Rules the video screen follows: when to report, where to carry on from.</summary>
    public static class YouTubePlayback
    {
        /// <summary>How often a playing video reports its place.</summary>
        public const long ReportEveryMs = 15000;

        public static bool ReportDue(long nowMs, long lastReportMs, bool playing, bool live) =>
            playing && !live && nowMs - lastReportMs >= ReportEveryMs;

        /// <summary>The place to report when the video has ended: its whole length (so it shows as watched), if known.</summary>
        public static double? EndedPosition(double? durationS) => durationS;

        /// <summary>A route parameter that is a video key: trimmed, or null when empty.</summary>
        public static string VideoId(object parameter)
        {
            var s = parameter as string;
            return string.IsNullOrWhiteSpace(s) ? null : s.Trim();
        }
    }
}
