using Tachyon.XboxNative.PhotoScreens;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        /// <summary>The full-screen photo viewer; the parameter is a <see cref="PhotoViewerArgs"/>.</summary>
        public const string PhotoViewer = "photo-viewer";

        // A photos library's timeline (the parameter is the library id) and its full-screen viewer.
        static partial void RegisterPhotos(Router r)
        {
            r.Map<PhotosPage>(Photos);
            r.Map<PhotoViewerPage>(PhotoViewer);
        }
    }
}
