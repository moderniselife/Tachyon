using Tachyon.Core;
using Tachyon.XboxNative.YouTubeScreens;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        /// <summary>One YouTube channel's videos; the parameter is the channel id.</summary>
        public const string YouTubeChannel = "youtube-channel";

        // The YouTube section, a channel, and the video player. "youtube-play" is the route a title page's trailer opens too
        // (TitleRoutes.Trailer): its parameter is the YouTube video key.
        static partial void RegisterYouTube(Router r)
        {
            r.Map<YouTubePage>(YouTube);
            r.Map<ChannelVideosPage>(YouTubeChannel);
            r.Map<YouTubePlayerPage>(TitleRoutes.Trailer);
        }
    }
}
