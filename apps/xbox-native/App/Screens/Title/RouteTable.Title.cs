namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        /// <summary>A film or show the library doesn't have (the parameter is <c>TitleRoutes.TmdbArg(mediaType, tmdbId)</c>).</summary>
        public const string TmdbPage = Tachyon.Core.TitleRoutes.Tmdb;

        // "title" opens a title of the library (the parameter is its id); "tmdb" one the library doesn't have.
        static partial void RegisterTitle(Router r)
        {
            r.Map<Tachyon.XboxNative.Titles.TitlePage>(Title);
            r.Map<Tachyon.XboxNative.Titles.TmdbTitlePage>(TmdbPage);
        }
    }
}
