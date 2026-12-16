using Tachyon.XboxNative.Player;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        // The player screen. The parameter is a PlayerArgs, or just a title id.
        static partial void RegisterPlayer(Router r) => r.Map<PlayerPage>(Player);
    }
}
