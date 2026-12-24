using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using Tachyon.Core.Playback;

namespace Tachyon.Core
{
    /// <summary>ISO 8601 times of the guide, as milliseconds since 1970 (Iso in Android's Logic2.kt).</summary>
    public static class LiveTime
    {
        public static long? Parse(string iso)
        {
            DateTimeOffset t;
            if (string.IsNullOrWhiteSpace(iso)) return null;
            if (!DateTimeOffset.TryParse(iso, CultureInfo.InvariantCulture, DateTimeStyles.AssumeUniversal, out t)) return null;
            return t.ToUnixTimeMilliseconds();
        }

        /// <summary>"2026-12-17T09:30:00Z".</summary>
        public static string Format(long ms) =>
            DateTimeOffset.FromUnixTimeMilliseconds(ms).UtcDateTime.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'", CultureInfo.InvariantCulture);

        /// <summary>How far through the programme it is at <paramref name="nowMs"/>, 0 to 1.</summary>
        public static double Progress(Programme p, long nowMs)
        {
            var s = Parse(p == null ? null : p.Start);
            var e = Parse(p == null ? null : p.Stop);
            if (!s.HasValue || !e.HasValue || e.Value <= s.Value) return 0;
            return Math.Max(0, Math.Min(1, (double)(nowMs - s.Value) / (e.Value - s.Value)));
        }

        public static bool Airing(Programme p, long nowMs)
        {
            var s = Parse(p == null ? null : p.Start);
            var e = Parse(p == null ? null : p.Stop);
            return s.HasValue && e.HasValue && s.Value <= nowMs && e.Value > nowMs;
        }
    }

    public static class LiveLogic
    {
        /// <summary>The player's session for a live channel: always HLS, the channel as its title, no position to resume.</summary>
        public static PlaySession ToSession(LivePlayAnswer a)
        {
            var url = string.IsNullOrWhiteSpace(a.HlsUrl) ? a.Url : a.HlsUrl;
            return new PlaySession
            {
                Id = a.Id,
                Title = new PlayItem { Id = a.Channel == null ? "" : a.Channel.Id, Kind = "channel", Title = ChannelLabel(a.Channel) },
                Url = url,
                HlsUrl = url,
                Mime = string.IsNullOrWhiteSpace(a.Mime) ? "application/vnd.apple.mpegurl" : a.Mime,
                // "direct" would make the player use Url as a plain file; a live stream is always the playlist
                Method = string.IsNullOrWhiteSpace(a.Method) || a.Method == "direct" ? "remux" : a.Method,
                Reasons = a.Reasons ?? new List<string>(),
                Ready = true,
            };
        }

        /// <summary>"5  Seven HD".</summary>
        public static string ChannelLabel(Channel c)
        {
            if (c == null) return "";
            return string.IsNullOrWhiteSpace(c.Number) ? c.Name : c.Number + "  " + c.Name;
        }

        /// <summary>What a channel is airing at <paramref name="nowMs"/> (the guide's "now" can lag a refresh behind), or null.</summary>
        public static Programme Airing(Channel c, long nowMs) => c != null && LiveTime.Airing(c.Now, nowMs) ? c.Now : null;

        static bool Has(Programme p, string pattern) =>
            p.Categories != null && p.Categories.Any(x => x != null && x.IndexOf(pattern, StringComparison.OrdinalIgnoreCase) >= 0);

        /// <summary>
        /// The airing for the billboard (pickFeatured on the web): live sport, or a film, that has a picture (one well under way but not
        /// nearly over first; sport before films), else what a favourite channel is showing, else anything with a picture, else anything on.
        /// </summary>
        public static LiveFeatured PickFeatured(IEnumerable<Channel> channels, long nowMs)
        {
            var live = (channels ?? Enumerable.Empty<Channel>())
                .Select(c => new LiveFeatured { Channel = c, Programme = Airing(c, nowMs) })
                .Where(f => f.Programme != null).ToList();
            Func<LiveFeatured, int> art = f => string.IsNullOrWhiteSpace(f.Programme.Icon) ? 1 : 0;
            Func<LiveFeatured, bool> sport = f => Has(f.Programme, "sport");
            Func<LiveFeatured, int> sweet = f => { var x = LiveTime.Progress(f.Programme, nowMs); return x >= 0.1 && x <= 0.85 ? 0 : 1; };
            // OrderBy is stable: channels keep their order within a rank
            var headline = live.Where(f => art(f) == 0 && (sport(f) || Has(f.Programme, "movie") || Has(f.Programme, "film")))
                .OrderBy(f => sweet(f) * 2 + (sport(f) ? 0 : 1)).FirstOrDefault();
            if (headline != null) return headline;
            var fav = live.Where(f => f.Channel.Favourite).OrderBy(art).FirstOrDefault();
            return fav ?? live.OrderBy(art).FirstOrDefault();
        }

        /// <summary>"5 channels" / "1 channel", with thousands separated.</summary>
        public static string ChannelCountLabel(int n) => n.ToString("N0", CultureInfo.CurrentCulture) + (n == 1 ? " channel" : " channels");

        /// <summary>"5 channels · 4 on now".</summary>
        public static string NetworkCounts(int channelCount, int onNowCount) => ChannelCountLabel(channelCount) + " · " + onNowCount.ToString("N0", CultureInfo.CurrentCulture) + " on now";

        /// <summary>The line under "Live TV" on the Networks tab.</summary>
        public static string NetworksSubtitle(IReadOnlyCollection<LiveNetwork> networks)
        {
            var n = networks.Count;
            var channels = networks.Sum(x => x.ChannelCount);
            return n.ToString("N0", CultureInfo.CurrentCulture) + (n == 1 ? " network" : " networks") + " · " + ChannelCountLabel(channels)
                + " · on now across free-to-air and your own channels";
        }

        /// <summary>The path of a network's logo on the server: the lead channel's logo (the server fetches and keeps tuner logos), else the stored picture.</summary>
        public static string NetworkLogoPath(string logo, string logoChannelId)
        {
            if (string.IsNullOrWhiteSpace(logo)) return null;
            var remote = logo.StartsWith("http://", StringComparison.OrdinalIgnoreCase) || logo.StartsWith("https://", StringComparison.OrdinalIgnoreCase);
            if (remote && !string.IsNullOrWhiteSpace(logoChannelId)) return "/api/v1/livetv/channels/" + Uri.EscapeDataString(logoChannelId) + "/logo";
            return logo;
        }

        /// <summary>"Sports · started 9:57 PM · until 10:57 PM. Then News at 10:57 PM." (the clock is passed in so this stays testable).</summary>
        public static string AiringLine(Programme p, Channel c, Func<long, string> clock)
        {
            var parts = new List<string>();
            var cat = p.Categories == null ? null : p.Categories.FirstOrDefault(x => !string.IsNullOrWhiteSpace(x));
            if (cat != null) parts.Add(cat);
            var s = LiveTime.Parse(p.Start);
            var e = LiveTime.Parse(p.Stop);
            if (s.HasValue) parts.Add("started " + clock(s.Value));
            if (e.HasValue) parts.Add("until " + clock(e.Value));
            var line = string.Join(" · ", parts);
            var next = c == null ? null : c.Next;
            var nextAt = next == null ? null : LiveTime.Parse(next.Start);
            if (next != null && nextAt.HasValue) return line + ". Then " + next.Title + " at " + clock(nextAt.Value) + ".";
            return line + ".";
        }

        /// <summary>The line under a channel's name: "HD", the region and the tuner, joined with dots.</summary>
        public static string ChannelDetail(Channel c)
        {
            var parts = new List<string>();
            if (c.Hd) parts.Add("HD");
            if (!string.IsNullOrWhiteSpace(c.Region)) parts.Add(c.Region);
            if (!string.IsNullOrWhiteSpace(c.TunerName)) parts.Add(c.TunerName);
            return string.Join("  ·  ", parts);
        }
    }

    /// <summary>One programme cell in the guide grid.</summary>
    public sealed class GuideCell
    {
        public Programme Programme { get; set; }
        public double X { get; set; }
        public double Width { get; set; }
        public bool StartsBefore { get; set; }
        public bool EndsAfter { get; set; }
    }

    /// <summary>
    /// Time to pixels for the guide grid (GuideLayout in Android's Logic2.kt). The window is [StartMs, EndMs);
    /// programmes are clipped to it and no cell is narrower than <see cref="MinWidth"/>, so every title can be focused.
    /// </summary>
    public sealed class GuideLayout
    {
        public const double Gap = 4;

        public GuideLayout(long startMs, long endMs, double pxPerMinute = 6, double minWidth = 48)
        {
            StartMs = startMs;
            EndMs = endMs;
            PxPerMinute = pxPerMinute;
            MinWidth = minWidth;
        }

        public long StartMs { get; }
        public long EndMs { get; }
        public double PxPerMinute { get; }
        public double MinWidth { get; }

        public double TotalWidth => XFor(EndMs);

        public double XFor(long timeMs) => (Math.Max(StartMs, Math.Min(EndMs, timeMs)) - StartMs) / 60000.0 * PxPerMinute;

        /// <summary>Null when the programme does not overlap the window.</summary>
        public GuideCell Cell(Programme p)
        {
            var s = LiveTime.Parse(p.Start);
            var e = LiveTime.Parse(p.Stop);
            if (!s.HasValue || !e.HasValue) return null;
            if (e.Value <= StartMs || s.Value >= EndMs || e.Value <= s.Value) return null;
            var x = XFor(s.Value);
            var w = Math.Max(MinWidth, XFor(e.Value) - x) - Gap;
            return new GuideCell { Programme = p, X = x, Width = Math.Max(MinWidth - Gap, w), StartsBefore = s.Value < StartMs, EndsAfter = e.Value > EndMs };
        }

        public List<GuideCell> Cells(IEnumerable<Programme> programmes) =>
            (programmes ?? Enumerable.Empty<Programme>()).Select(Cell).Where(c => c != null).OrderBy(c => c.X).ToList();

        /// <summary>X of the "now" line, or null when now is outside the window.</summary>
        public double? NowX(long nowMs) => nowMs >= StartMs && nowMs < EndMs ? XFor(nowMs) : (double?)null;

        /// <summary>Time ticks at every <paramref name="stepMinutes"/> on the clock, with their x offsets.</summary>
        public List<KeyValuePair<long, double>> Ticks(int stepMinutes = 30)
        {
            var step = stepMinutes * 60000L;
            var t = (long)Math.Ceiling(StartMs / (double)step) * step;
            var list = new List<KeyValuePair<long, double>>();
            while (t < EndMs) { list.Add(new KeyValuePair<long, double>(t, XFor(t))); t += step; }
            return list;
        }

        /// <summary>The programme airing at <paramref name="timeMs"/>, if any.</summary>
        public static Programme At(IEnumerable<Programme> programmes, long timeMs) =>
            (programmes ?? Enumerable.Empty<Programme>()).FirstOrDefault(p => LiveTime.Airing(p, timeMs));

        /// <summary>A window starting an hour before the half hour that holds <paramref name="nowMs"/>, six hours long.</summary>
        public static GuideLayout Around(long nowMs, int hoursBefore = 1, int hoursAfter = 5, double pxPerMinute = 6)
        {
            const long half = 30 * 60000L;
            var start = (nowMs / half) * half - hoursBefore * 3600000L;
            return new GuideLayout(start, start + (hoursBefore + hoursAfter) * 3600000L, pxPerMinute);
        }
    }
}
