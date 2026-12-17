using Tachyon.XboxNative.YouTubeScreens;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        /// <summary>One YouTube channel's videos; the parameter is the channel id.</summary>
        public const string YouTubeChannel = "youtube-channel";

        // The YouTube section and a channel. Videos (and a title's trailer) play in the main player: PlayerArgs.YouTubeId.
        static partial void RegisterYouTube(Router r)
        {
            r.Map<YouTubePage>(YouTube);
            r.Map<ChannelVideosPage>(YouTubeChannel);
        }
    }
}
