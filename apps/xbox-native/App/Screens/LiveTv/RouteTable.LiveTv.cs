using Tachyon.XboxNative.LiveScreens;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        /// <summary>Parameter of the Live route that opens on the guide grid instead of the channel list.</summary>
        public const string LiveGuide = "guide";

        /// <summary>One network's page; the parameter is the network's id.</summary>
        public const string LiveNetwork = "live-network";

        // Live TV: the networks, the channel list and the guide grid, and a network's own page. A channel plays through the player
        // route (PlayerArgs.ChannelId).
        // (This is the Live area's hook: RegisterAll calls RegisterLive.)
        static partial void RegisterLive(Router r)
        {
            r.Map<LiveTvPage>(Live);
            r.Map<LiveNetworkPage>(LiveNetwork);
        }
    }
}
