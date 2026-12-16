using System.Linq;
using System.Globalization;

namespace Tachyon.Core
{
    /// <summary>The words on the collection, playlist and My List screens.</summary>
    public static class ListsLogic
    {
        /// <summary>"1 h 20 min", "45 min"; null when there is no length.</summary>
        public static string Runtime(long ms)
        {
            if (ms <= 0) return null;
            var minutes = (ms + 30000) / 60000;
            if (minutes < 1) minutes = 1;
            var h = minutes / 60;
            var m = minutes % 60;
            if (h == 0) return m.ToString(CultureInfo.InvariantCulture) + " min";
            return m == 0 ? h.ToString(CultureInfo.InvariantCulture) + " h" : h.ToString(CultureInfo.InvariantCulture) + " h " + m.ToString(CultureInfo.InvariantCulture) + " min";
        }

        public static string Plural(int n, string one, string many) =>
            n.ToString(CultureInfo.InvariantCulture) + " " + (n == 1 ? one : many);

        /// <summary>"12 titles" under a collection.</summary>
        public static string CollectionLine(CollectionSummary c) => Plural(c.Count, "title", "titles");

        /// <summary>"12 items · 1 h 20 min" under a playlist.</summary>
        public static string PlaylistLine(int count, long durationMs)
        {
            var items = Plural(count, "item", "items");
            var run = Runtime(durationMs);
            return run == null ? items : items + " · " + run;
        }

        /// <summary>The line under a playlist entry: an episode's code and name, or the card's own detail line.</summary>
        public static string EntryLine(TitleCard t) =>
            t.IsEpisode ? string.Join("  ", new[] { t.Code, t.Title }.Where(s => !string.IsNullOrWhiteSpace(s))) : (t.Meta ?? "");

        /// <summary>The name of a playlist entry: an episode shows its show.</summary>
        public static string EntryName(TitleCard t) => t.IsEpisode ? (t.ShowTitle ?? t.Title) : t.Title;

        public static string EmptyCollections(string query) =>
            string.IsNullOrWhiteSpace(query) ? "No collections yet." : "No collection called \"" + query.Trim() + "\".";
    }
}
