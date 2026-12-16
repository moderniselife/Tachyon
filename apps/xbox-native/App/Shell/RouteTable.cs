namespace Tachyon.XboxNative.Shell
{
    /// <summary>
    /// Every screen's route. Each area owns one partial method and fills it in a file of its own
    /// (for example App/Home/RouteTable.Home.cs), so areas can be built side by side without
    /// touching each other's files. An area with no implementation yet simply registers nothing.
    /// </summary>
    public static partial class RouteTable
    {
        public const string Auth = "auth";
        public const string Home = "home";
        public const string Title = "title";
        public const string Library = "library";
        public const string Player = "player";
        public const string Live = "live";
        public const string NewHot = "newhot";
        public const string Requests = "requests";
        public const string Music = "music";
        public const string Photos = "photos";
        public const string Books = "books";
        public const string YouTube = "youtube";
        public const string Settings = "settings";

        internal static void RegisterAll(Router r)
        {
            // The preview shell: the start page. The Home area replaces it with the real Home.
            r.Map<MainPage>(Home);
            RegisterAuth(r);
            RegisterHome(r);
            RegisterTitle(r);
            RegisterLibrary(r);
            RegisterPlayer(r);
            RegisterLive(r);
            RegisterNewHot(r);
            RegisterRequests(r);
            RegisterMusic(r);
            RegisterPhotos(r);
            RegisterBooks(r);
            RegisterYouTube(r);
            RegisterSettings(r);
        }

        static partial void RegisterAuth(Router r);
        static partial void RegisterHome(Router r);
        static partial void RegisterTitle(Router r);
        static partial void RegisterLibrary(Router r);
        static partial void RegisterPlayer(Router r);
        static partial void RegisterLive(Router r);
        static partial void RegisterNewHot(Router r);
        static partial void RegisterRequests(Router r);
        static partial void RegisterMusic(Router r);
        static partial void RegisterPhotos(Router r);
        static partial void RegisterBooks(Router r);
        static partial void RegisterYouTube(Router r);
        static partial void RegisterSettings(Router r);
    }
}
