using Tachyon.Core;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;

namespace Tachyon.XboxNative.Home
{
    /// <summary>Where Home and the category pages send you, and the image addresses they need.</summary>
    static class HomeNav
    {
        /// <summary>The route of a category's page; the parameter is the category id.</summary>
        public const string Category = RouteTable.Category;

        static ShellPage Shell => ShellPage.Current;

        /// <summary>A card was chosen: an episode that can play starts playing; anything else opens its page.</summary>
        public static void Open(TitleCard card, string surface = null, int slot = 0)
        {
            ImpressionLog.Shared.RecordOpened(card, surface, slot);
            if (card.IsEpisode && card.Playable) Play(card.Id);
            else OpenTitle(card.Id);
        }

        public static void OpenTitle(string id) => Shell?.Go(RouteTable.Title, id);

        /// <summary>Starts playing a title or episode (the player's route takes its id).</summary>
        public static void Play(string id) => Shell?.Go(RouteTable.Player, id);

        public static void OpenCategory(string id) => Shell?.Go(Category, id);

        /// <summary>A title the library doesn't have: its page, where it can be requested. The same route and argument ("movie:603")
        /// Search and Discover use (SearchRoutes.Tmdb); the Requests area registers the page.</summary>
        public static void OpenTmdb(string mediaType, long tmdbId) => Shell?.Go("tmdb", mediaType + ":" + tmdbId);

        /// <summary>Shows and Movies chips: the library, as the top bar's own items do.</summary>
        public static void OpenLibrary(string id) => Shell?.GoTop(RouteTable.Library, id);

        // ---- pictures ----

        public static string Url(string path, int width)
            => Urls.Media(AppSession.Api.BaseUrl, path, AppSession.Store.Current.Token, width);

        public static string Poster(Art art, int width = 400) => Url(art?.Poster ?? art?.Thumb, width);
        public static string Thumb(Art art, int width = 640) => Url(art?.Thumb ?? art?.Backdrop ?? art?.Poster, width);
        public static string Backdrop(Art art, int width = 1920) => Url(art?.Backdrop ?? art?.Thumb ?? art?.Poster, width);
    }
}
