using System.Collections.Generic;
using System.Linq;

namespace Tachyon.Core
{
    public enum HomeBlockKind { Chart, Row, Moods, Band }

    /// <summary>One thing on Home under the billboard, in order.</summary>
    public sealed class HomeBlock
    {
        public HomeBlockKind Kind { get; set; }
        public Row Row { get; set; }
        public RowAbout About { get; set; }
        public Chart Chart { get; set; }
        public Moods Moods { get; set; }
        public Band Band { get; set; }
        /// <summary>Row only: wide stills instead of posters.</summary>
        public bool Landscape { get; set; }
        /// <summary>Row only: the card after which titles to request show (-1 for none).</summary>
        public int RequestAt { get; set; } = -1;
    }

    /// <summary>
    /// Which blocks Home shows and in what order (HomeContent in Android's HomeScreen.kt, TV branch): one Top 10
    /// under the billboard, or under Continue watching when that comes first; the mood tiles and the weekend band
    /// follow the row they name, or come last. Empty rows are left out.
    /// </summary>
    public static class HomeLayout
    {
        public static List<HomeBlock> Plan(HomeData data)
        {
            var blocks = new List<HomeBlock>();
            if (data == null) return blocks;
            var top = data.Charts.FirstOrDefault(c => c.Items.Count > 0);
            var rows = data.Rows.Where(r => r.Items.Count > 0).ToList();
            var chartAfterContinue = rows.Count > 0 && rows[0].Id == "continue";
            if (top != null && !chartAfterContinue) blocks.Add(new HomeBlock { Kind = HomeBlockKind.Chart, Chart = top });

            var anchor = data.Moods?.After ?? data.Band?.After;
            var anchored = anchor != null && rows.Any(r => r.Id == anchor);
            foreach (var row in rows)
            {
                data.About.TryGetValue(row.Id, out var about);
                // on a TV, category rows are wide stills (the design's TV Home)
                var landscape = row.Landscape || row.Id.StartsWith("category:", System.StringComparison.Ordinal);
                blocks.Add(new HomeBlock
                {
                    Kind = HomeBlockKind.Row, Row = row, About = about, Landscape = landscape,
                    RequestAt = landscape ? -1 : System.Math.Min(2, row.Items.Count - 1),
                });
                if (top != null && chartAfterContinue && row.Id == "continue") blocks.Add(new HomeBlock { Kind = HomeBlockKind.Chart, Chart = top });
                if (anchored && row.Id == anchor) AddExtras(blocks, data);
            }
            if (!anchored) AddExtras(blocks, data);
            return blocks;
        }

        static void AddExtras(List<HomeBlock> blocks, HomeData data)
        {
            if (data.Moods != null && data.Moods.Tiles.Count > 0) blocks.Add(new HomeBlock { Kind = HomeBlockKind.Moods, Moods = data.Moods });
            if (data.Band != null && data.Band.Items.Count > 0) blocks.Add(new HomeBlock { Kind = HomeBlockKind.Band, Band = data.Band });
        }

        /// <summary>The billboard's main button: "Resume E1092 · 18 min left", "Play E3" or "Play".</summary>
        public static string ResumeLine(Hero hero)
        {
            var n = hero?.Next;
            if (n == null) return "Play";
            var code = string.IsNullOrWhiteSpace(n.Code) ? "" : " " + n.Code.Trim();
            if ((n.PositionMs ?? 0) > 0)
            {
                var left = TimeLeft(n.DurationMs, n.PositionMs);
                return "Resume" + code + (left != null ? " · " + left : "");
            }
            return "Play" + code;
        }

        /// <summary>"14 min left" from duration and position, or null.</summary>
        public static string TimeLeft(long? durationMs, long? positionMs)
        {
            if (durationMs == null || positionMs == null || durationMs <= 0) return null;
            var mins = System.Math.Max(1L, (durationMs.Value - positionMs.Value + 59999) / 60000);
            return mins + " min left";
        }

        /// <summary>What Play plays: the next episode, or the film itself; null for a show with nothing ready (open its page).</summary>
        public static string PlayTarget(Hero hero)
        {
            if (hero == null) return null;
            if (hero.Next != null) return hero.Next.Id;
            return hero.Kind == "movie" ? hero.Id : null;
        }

        /// <summary>The billboard's line under the title: "New episode · 1093 eps".</summary>
        public static string MetaLine(Hero hero)
        {
            var parts = new List<string>();
            if (!string.IsNullOrWhiteSpace(hero.Label)) parts.Add(hero.Label);
            if (!string.IsNullOrWhiteSpace(hero.Meta)) parts.Add(hero.Meta);
            return string.Join(" · ", parts);
        }

        /// <summary>The little label on a chart poster that isn't in the library.</summary>
        public static string ChartBadge(ChartItem item)
        {
            if (item.Requested != null) return "Requested";
            if (item.Wanted) return "On your list";
            return "Not here yet";
        }

        /// <summary>The line under a continue-watching card: "E5 · 21 min left", or the card's own meta.</summary>
        public static string EpisodeLine(TitleCard c)
        {
            var parts = new List<string>();
            if (!string.IsNullOrWhiteSpace(c.Code)) parts.Add(c.Code);
            var left = TimeLeft(c.DurationMs, c.PositionMs);
            if (left != null) parts.Add(left);
            return parts.Count == 0 ? (c.Meta ?? "") : string.Join(" · ", parts);
        }

        /// <summary>The title of a landscape card: an episode shows its show.</summary>
        public static string CardTitle(TitleCard c) => c.IsEpisode ? (c.ShowTitle ?? c.Title) : c.Title;

        /// <summary>The page the (i) under a card opens, or null when the card has none: a card that plays when chosen
        /// (an episode to continue) gets one to the show's page, to pick another episode; the rest already open their page.</summary>
        public static string InfoTarget(TitleCard c) => c.IsEpisode && c.Playable ? (string.IsNullOrEmpty(c.ShowId) ? c.Id : c.ShowId) : null;

        /// <summary>The line under a landscape card.</summary>
        public static string CardMeta(TitleCard c) => c.IsEpisode ? EpisodeLine(c) : c.Meta;
    }
}
