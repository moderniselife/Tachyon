using Tachyon.XboxNative.MusicScreens;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        /// <summary>One album's page; the parameter is the album id.</summary>
        public const string AlbumDetail = "album";
        /// <summary>One artist's page; the parameter is the artist id.</summary>
        public const string ArtistDetail = "artist";
        /// <summary>The music that is playing: the cover, seek bar, controls and queue.</summary>
        public const string NowPlaying = "nowplaying";
        /// <summary>One music playlist; the parameter is the playlist id.</summary>
        public const string MusicPlaylist = "musicplaylist";

        // A music library (the Music route; the parameter is the library id), an album, an artist and Now Playing.
        static partial void RegisterMusic(Router r)
        {
            r.Map<MusicPage>(Music);
            r.Map<AlbumPage>(AlbumDetail);
            r.Map<ArtistPage>(ArtistDetail);
            r.Map<NowPlayingPage>(NowPlaying);
            r.Map<MusicPlaylistPage>(MusicPlaylist);
        }
    }
}
