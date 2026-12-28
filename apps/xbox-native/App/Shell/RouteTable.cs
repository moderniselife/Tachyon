using Tachyon.Core.Design;

namespace Tachyon.XboxNative.Shell
{
    /// <summary>
    /// Every screen's route. Each area owns one partial method and fills it in a file of its own
    /// (for example App/Home/RouteTable.Home.cs), so areas can be built side by side without
    /// touching each other's files. An area with no implementation yet simply registers nothing.
    /// </summary>
    public static partial class RouteTable
    {
        // The names are shared with Core (NavRoutes) so the top bar's logic can be tested there.
        public const string Auth = NavRoutes.Auth;
        public const string Home = NavRoutes.Home;
        public const string Title = NavRoutes.Title;
        public const string WhatToWatch = NavRoutes.WhatToWatch;
        public const string Library = NavRoutes.Library;
        public const string Player = NavRoutes.Player;
        public const string Live = NavRoutes.Live;
        public const string NewHot = NavRoutes.NewHot;
        public const string Requests = NavRoutes.Requests;
        public const string Music = NavRoutes.Music;
        public const string Photos = NavRoutes.Photos;
        public const string Books = NavRoutes.Books;
        public const string YouTube = NavRoutes.YouTube;
        public const string Settings = NavRoutes.Settings;
        // Places the top bar and Browse open. A page is registered by the area that owns it.
        public const string Search = NavRoutes.Search;
        public const string Watchlist = NavRoutes.Watchlist;
        public const string Collections = NavRoutes.Collections;
        public const string Playlists = NavRoutes.Playlists;
        public const string Recordings = NavRoutes.Recordings;
        public const string Downloads = NavRoutes.Downloads;
        public const string Profiles = NavRoutes.Profiles;
        /// <summary>Watch together; the parameter is the party code.</summary>
        public const string Party = NavRoutes.Party;
        /// <summary>The Browse page (the shell's).</summary>
        public const string Browse = NavRoutes.Browse;
        /// <summary>The design gallery (debug builds only).</summary>
        public const string Gallery = NavRoutes.Gallery;

        internal static void RegisterAll(Router r)
        {
            // The preview shell: the start page. The Home area replaces it with the real Home.
            r.Map<MainPage>(Home);
            r.Map<BrowsePage>(Browse);
#if DEBUG
            r.Map<Design.GalleryPage>(Gallery);
#endif
            RegisterAuth(r);
            RegisterHome(r);
            RegisterTitle(r);
            RegisterWhatToWatch(r);
            RegisterLibrary(r);
            RegisterPlayer(r);
            RegisterLive(r);
            RegisterNewHot(r);
            RegisterMyList(r);
            RegisterRequests(r);
            RegisterDownloads(r);
            RegisterMusic(r);
            RegisterPhotos(r);
            RegisterBooks(r);
            RegisterYouTube(r);
            RegisterSettings(r);
            RegisterRecordings(r);
        }

        static partial void RegisterAuth(Router r);
        static partial void RegisterHome(Router r);
        static partial void RegisterTitle(Router r);
        static partial void RegisterWhatToWatch(Router r);
        static partial void RegisterLibrary(Router r);
        static partial void RegisterPlayer(Router r);
        static partial void RegisterLive(Router r);
        static partial void RegisterNewHot(Router r);
        static partial void RegisterMyList(Router r);
        static partial void RegisterRequests(Router r);
        static partial void RegisterDownloads(Router r);
        static partial void RegisterMusic(Router r);
        static partial void RegisterPhotos(Router r);
        static partial void RegisterBooks(Router r);
        static partial void RegisterYouTube(Router r);
        static partial void RegisterSettings(Router r);
        static partial void RegisterRecordings(Router r);
    }
}
