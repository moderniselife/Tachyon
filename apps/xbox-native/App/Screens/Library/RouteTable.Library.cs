using Tachyon.Core;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.SearchScreens;
using Tachyon.XboxNative.TasteScreens;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        // The library grids (Shows, Movies and any other video library; the parameter is the library id).
        // Search and the taste set-up are mapped here too: RegisterAll has a hook for the libraries and none for Search.
        static partial void RegisterLibrary(Router r)
        {
            r.Map<LibraryPage>(Library);
            r.Map<SearchPage>(Search);
            r.Map<TastePage>(SearchRoutes.Taste);
        }
    }
}
