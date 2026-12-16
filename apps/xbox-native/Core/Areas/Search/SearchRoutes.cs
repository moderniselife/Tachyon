namespace Tachyon.Core
{
    /// <summary>Route names this area adds to the shared ones in <see cref="Tachyon.Core.Design.NavRoutes"/>.</summary>
    public static class SearchRoutes
    {
        /// <summary>The taste onboarding and "Your taste" editor. Parameter: <see cref="TasteEdit"/> to edit, none for the first-run set-up.</summary>
        public const string Taste = "taste";
        public const string TasteEdit = "edit";

        /// <summary>
        /// A title the library doesn't have (details and Request). The page belongs to the Requests area; Search and
        /// Discover open it with <see cref="TmdbArg"/> as the parameter. Until it is registered the shell says it isn't ready.
        /// </summary>
        public const string Tmdb = "tmdb";

        /// <summary>"movie:603" or "tv:1399".</summary>
        public static string TmdbArg(string mediaType, long tmdbId) => mediaType + ":" + tmdbId;
    }
}
