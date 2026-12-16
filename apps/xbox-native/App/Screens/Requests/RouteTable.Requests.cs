using Tachyon.XboxNative.RequestScreens;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        // Requests: Browse's row, and Search's "Request it" (the parameter is the text typed there).
        static partial void RegisterRequests(Router r) => r.Map<RequestsPage>(Requests);
    }
}
