using Tachyon.XboxNative.NewHotScreens;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        // New & Hot (the top bar's place of that name).
        static partial void RegisterNewHot(Router r) => r.Map<NewHotPage>(NewHot);
    }
}
