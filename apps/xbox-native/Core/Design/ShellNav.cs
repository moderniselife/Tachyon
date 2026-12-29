using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;

namespace Tachyon.Core.Design
{
    /// <summary>Route names. The app's RouteTable uses these same strings.</summary>
    public static class NavRoutes
    {
        public const string Home = "home";
        public const string Search = "search";
        public const string Library = "library";
        public const string Live = "live";
        public const string NewHot = "newhot";
        public const string Watchlist = "watchlist";
        public const string Browse = "browse";
        public const string Collections = "collections";
        public const string Playlists = "playlists";
        public const string Recordings = "recordings";
        public const string Downloads = "downloads";
        public const string Requests = "requests";
        public const string Music = "music";
        public const string Photos = "photos";
        public const string Books = "books";
        public const string YouTube = "youtube";
        public const string Settings = "settings";
        public const string Profiles = "profiles";
        public const string Party = "party";
        /// <summary>One Home category's page (the "category" route of the Home area); it belongs to Home, not to Browse.</summary>
        public const string Category = "category";
        public const string Title = "title";
        /// <summary>"Not sure what to watch?": a few questions and a pick (opened from a card on Home).</summary>
        public const string WhatToWatch = "what-to-watch";
        public const string Player = "player";
        public const string Auth = "auth";
        public const string Gallery = "gallery";
        /// <summary>Not a page: Browse's "Join a watch party" opens a code dialog.</summary>
        public const string JoinParty = "join-party";
    }

    public sealed class ShellLibrary
    {
        public string Id { get; set; }
        public string Name { get; set; }
        /// <summary>movies, shows, anime, music, photos or books.</summary>
        public string Kind { get; set; }
    }

    /// <summary>What the server offers; the top bar and Browse come from this (Features in Root.kt).</summary>
    public sealed class ShellFeatures
    {
        static readonly string[] VideoKinds = { "movies", "shows", "anime" };

        public List<ShellLibrary> Libraries { get; set; } = new List<ShellLibrary>();
        public bool LiveEnabled { get; set; }
        public bool RequestsEnabled { get; set; }
        public bool YouTubeEnabled { get; set; }

        /// <summary>Asks the server (FeaturesVm in Vms2.kt). Each part stands alone: one that fails is left out, or stays as it was in <paramref name="before"/>.</summary>
        public static async Task<ShellFeatures> LoadAsync(ApiClient api, ShellFeatures before = null)
        {
            before = before ?? new ShellFeatures();
            async Task<T> Or<T>(Func<Task<T>> ask, T fallback)
            {
                try { return await ask().ConfigureAwait(false); }
                catch (Exception) { return fallback; }
            }
            var libraries = Or(async () => (await api.LibrariesAsync().ConfigureAwait(false))
                .Select(l => new ShellLibrary { Id = l.Id, Name = l.Name, Kind = l.Kind }).ToList(), before.Libraries);
            var live = Or(async () => (await api.LiveStatusAsync().ConfigureAwait(false)).Enabled, before.LiveEnabled);
            var requests = Or(async () => (await api.TitleRequestsStatusAsync().ConfigureAwait(false)).Enabled, before.RequestsEnabled);
            var youtube = Or(async () => (await api.YouTubeStatusAsync().ConfigureAwait(false)).Visible, before.YouTubeEnabled);
            return new ShellFeatures
            {
                Libraries = await libraries.ConfigureAwait(false), LiveEnabled = await live.ConfigureAwait(false),
                RequestsEnabled = await requests.ConfigureAwait(false), YouTubeEnabled = await youtube.ConfigureAwait(false),
            };
        }

        /// <summary>The same places: nothing in the bar or Browse has to change.</summary>
        public bool Same(ShellFeatures o) => o != null && LiveEnabled == o.LiveEnabled && RequestsEnabled == o.RequestsEnabled && YouTubeEnabled == o.YouTubeEnabled
            && Libraries.Select(l => l.Id + "|" + l.Name + "|" + l.Kind).SequenceEqual(o.Libraries.Select(l => l.Id + "|" + l.Name + "|" + l.Kind));

        public IEnumerable<ShellLibrary> Video => Libraries.Where(l => Array.IndexOf(VideoKinds, l.Kind) >= 0);
        public IEnumerable<ShellLibrary> Music => Libraries.Where(l => l.Kind == "music");
        public IEnumerable<ShellLibrary> Photos => Libraries.Where(l => l.Kind == "photos");
        public IEnumerable<ShellLibrary> Books => Libraries.Where(l => l.Kind == "books");
    }

    /// <summary>A place to go: a route and an optional argument (a library id).</summary>
    public sealed class NavTarget : IEquatable<NavTarget>
    {
        public NavTarget(string route, string arg = null) { Route = route; Arg = arg; }
        public string Route { get; }
        public string Arg { get; }
        public bool Equals(NavTarget o) => o != null && o.Route == Route && o.Arg == Arg;
        public override bool Equals(object o) => Equals(o as NavTarget);
        public override int GetHashCode() => (Route ?? "").GetHashCode() * 31 + (Arg ?? "").GetHashCode();
        public override string ToString() => Arg == null ? Route : Route + "/" + Arg;
    }

    public sealed class NavItem
    {
        public string Label { get; set; }
        public NavTarget Target { get; set; }
        public bool IsSearch => Target.Route == NavRoutes.Search;
        public bool IsBrowse => Target.Route == NavRoutes.Browse;
        /// <summary>True when the bar should light this item for the page being shown.</summary>
        internal Func<NavTarget, bool> Match { get; set; }
        public bool IsSelected(NavTarget current) => current != null && Match(current);
    }

    public sealed class BrowseRow
    {
        public string Label { get; set; }
        public NavTarget Target { get; set; }
    }

    /// <summary>The TV and PC top bar and the Browse page (tvItems and MoreScreen in Root.kt).</summary>
    public static class ShellNav
    {
        /// <summary>Search, Home, Shows, Movies, Live TV, New &amp; Hot, My List, Browse.</summary>
        public static List<NavItem> TopBar(ShellFeatures f)
        {
            f = f ?? new ShellFeatures();
            var items = new List<NavItem>();
            NavItem Simple(string label, string route) =>
                new NavItem { Label = label, Target = new NavTarget(route), Match = c => c.Route == route };

            items.Add(Simple("Search", NavRoutes.Search));
            items.Add(Simple("Home", NavRoutes.Home));
            var shows = f.Video.FirstOrDefault(l => l.Kind == "shows");
            var movies = f.Video.FirstOrDefault(l => l.Kind == "movies");
            var own = new List<NavTarget>();
            if (shows != null) { var t = new NavTarget(NavRoutes.Library, shows.Id); own.Add(t); items.Add(new NavItem { Label = "Shows", Target = t, Match = c => c.Equals(t) }); }
            if (movies != null) { var t = new NavTarget(NavRoutes.Library, movies.Id); own.Add(t); items.Add(new NavItem { Label = "Movies", Target = t, Match = c => c.Equals(t) }); }
            if (f.LiveEnabled) items.Add(Simple("Live TV", NavRoutes.Live));
            items.Add(Simple("New & Hot", NavRoutes.NewHot));
            items.Add(Simple("My List", NavRoutes.Watchlist));
            var ownRoutes = new HashSet<string> { NavRoutes.Home, NavRoutes.Search, NavRoutes.Live, NavRoutes.NewHot, NavRoutes.Watchlist };
            // Browse is lit for every page that lives under it: other libraries, Collections, Playlists...
            items.Add(new NavItem
            {
                Label = "Browse",
                Target = new NavTarget(NavRoutes.Browse),
                Match = c => !ownRoutes.Contains(c.Route) && !own.Contains(c)
                    && c.Route != NavRoutes.Category && c.Route != NavRoutes.Title && c.Route != NavRoutes.Player && c.Route != NavRoutes.Profiles && c.Route != NavRoutes.Auth,
            });
            return items;
        }

        /// <summary>The Browse page's rows on a TV: watch party, other libraries, music, Watchlist and the rest.</summary>
        public static List<BrowseRow> Browse(ShellFeatures f)
        {
            f = f ?? new ShellFeatures();
            var rows = new List<BrowseRow>();
            // the bar has the first library of each; everything else is here (a second films library too)
            var shows = f.Video.FirstOrDefault(l => l.Kind == "shows");
            var movies = f.Video.FirstOrDefault(l => l.Kind == "movies");
            void Add(string label, string route, string arg = null) => rows.Add(new BrowseRow { Label = label, Target = new NavTarget(route, arg) });
            Add("Join a watch party", NavRoutes.JoinParty);
            foreach (var l in f.Video.Where(l => l != shows && l != movies)) Add(l.Name, NavRoutes.Library, l.Id);
            foreach (var l in f.Music) Add(l.Name, NavRoutes.Music, l.Id);
            Add("Watchlist", NavRoutes.Watchlist);
            Add("Collections", NavRoutes.Collections);
            Add("Playlists", NavRoutes.Playlists);
            if (f.YouTubeEnabled) Add("YouTube", NavRoutes.YouTube);
            if (f.LiveEnabled) Add("Recordings", NavRoutes.Recordings);
            foreach (var l in f.Photos) Add(l.Name, NavRoutes.Photos, l.Id);
            foreach (var l in f.Books) Add(l.Name, NavRoutes.Books, l.Id);
            if (f.RequestsEnabled) Add("Requests", NavRoutes.Requests);
            Add("Downloads", NavRoutes.Downloads);
            Add("Settings", NavRoutes.Settings);
            return rows;
        }

        /// <summary>
        /// Pages that sit under the top bar. Sign-in, a title's page and the player draw the whole
        /// screen themselves (as on Android, where only pages wrapped in shell() have the bar).
        /// </summary>
        public static bool HasChrome(string route) =>
            route != NavRoutes.Auth && route != NavRoutes.Title && route != NavRoutes.Player && route != NavRoutes.Profiles;
    }
}
