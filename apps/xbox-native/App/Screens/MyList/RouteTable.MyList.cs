using Tachyon.XboxNative.ListScreens;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        /// <summary>One collection's page; the parameter is the collection id.</summary>
        public const string CollectionDetail = "collection";
        /// <summary>One playlist's page; the parameter is the playlist id.</summary>
        public const string PlaylistDetail = "playlist";

        // My List (the Watchlist route), Collections, Playlists and the page of each collection and playlist.
        static partial void RegisterMyList(Router r)
        {
            r.Map<MyListPage>(Watchlist);
            r.Map<CollectionsPage>(Collections);
            r.Map<CollectionPage>(CollectionDetail);
            r.Map<PlaylistsPage>(Playlists);
            r.Map<PlaylistPage>(PlaylistDetail);
        }
    }
}
