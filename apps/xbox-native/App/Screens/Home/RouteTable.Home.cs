using Tachyon.XboxNative.Home;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        /// <summary>One category's page; the parameter is the category id.</summary>
        public const string Category = "category";

        // Home replaces the preview start page; the category page is Home's own.
        static partial void RegisterHome(Router r)
        {
            r.Map<HomePage>(Home);
            r.Map<CategoryBrowsePage>(Category);
        }
    }
}
