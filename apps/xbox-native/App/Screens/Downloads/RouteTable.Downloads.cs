using Tachyon.XboxNative.DownloadScreens;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        // Downloads: Browse's row. The player plays a download when it is given PlayerArgs.OfflineJobId.
        static partial void RegisterDownloads(Router r) => r.Map<DownloadsPage>(Downloads);
    }
}
