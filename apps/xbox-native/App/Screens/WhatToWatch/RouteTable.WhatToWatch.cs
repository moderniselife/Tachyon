using Tachyon.XboxNative.WhatToWatchScreens;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        // "Not sure what to watch?" (the card on Home opens it).
        static partial void RegisterWhatToWatch(Router r) => r.Map<WhatToWatchPage>(WhatToWatch);
    }
}
