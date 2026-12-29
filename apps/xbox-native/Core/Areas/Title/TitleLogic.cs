using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using Tachyon.Core.Playback;

namespace Tachyon.Core
{
    /// <summary>An episode the library has, or one it is missing (exactly one of the two is set).</summary>
    public sealed class TitleSlot
    {
        public TitleCard Episode { get; set; }
        public TitleMissingEpisode Gap { get; set; }
    }

    /// <summary>Versions of a movie or episode with the same edition.</summary>
    public sealed class TitleVersionGroup
    {
        public string Edition { get; set; }
        public List<TitleVersion> Versions { get; set; }
        public string Name => TitleLogic.EditionName(Edition);
    }

    /// <summary>Pure helpers behind the title pages (Android's TitleLogic, Versions, Format, Stars and TmdbLogic).</summary>
    public static class TitleLogic
    {
        /// <summary>
        /// Where focus goes after the page is rebuilt and the control that had it is gone (a Request button turns into
        /// "Requested"): the same one if it is still there, otherwise the next one down the old order that is, so the
        /// person can keep going down the list. Null when nothing after it survives.
        /// </summary>
        public static string FocusKeyAfterRebuild(IList<string> before, string key, Func<string, bool> exists)
        {
            if (key == null || before == null) return null;
            if (exists(key)) return key;
            var at = before.IndexOf(key);
            if (at < 0) return null;
            for (var i = at + 1; i < before.Count; i++) if (exists(before[i])) return before[i];
            return null;
        }

        /// <summary>"Not for me" is stored as a rating of 2 of 10 (one star).</summary>
        public const int DislikeRating = 2;

        // ---- the Play button ----

        /// <summary>"Resume S02E05", "Play S01E01", or the fallback when there is no next episode.</summary>
        public static string HeroLabel(TitleCard next, string fallback)
        {
            if (next == null) return fallback;
            var code = next.Code ?? "";
            return ((next.PositionMs ?? 0) > 0 ? "Resume " + code : "Play " + code).Trim();
        }

        /// <summary>What Play opens: the next episode for a show or season, else the movie or episode itself; null when nothing plays.</summary>
        public static string PlayTarget(TitleDetail d)
        {
            if (d == null) return null;
            if (d.Next != null) return d.Next.Id;
            return d.Kind == "movie" || d.Kind == "episode" ? d.Id : null;
        }

        /// <summary>Said where the Play button would be when there is no file to play.</summary>
        public static string NothingToPlay(TitleDetail d) => IsMovieLike(d) ? "There is no copy of this in the library right now." : "There are no episodes of this in the library right now.";

        public static bool IsMovieLike(TitleDetail d) => d.Kind == "movie" || d.Kind == "episode";

        public static bool IsWatched(TitleDetail d) => d.Watched || (d.Progress ?? 0.0) >= 0.9;

        /// <summary>The season to show first: the one that has the next episode, else the first.</summary>
        public static TitleCard PickSeason(TitleDetail d, TitleCard current)
        {
            var seasons = d.Seasons;
            if (seasons.Count == 0) return null;
            if (current != null)
            {
                var same = seasons.FirstOrDefault(s => s.Id == current.Id);
                if (same != null) return same;
            }
            if (d.Next?.SeasonNumber != null)
            {
                var mine = seasons.FirstOrDefault(s => s.Number != null && s.Number == d.Next.SeasonNumber);
                if (mine != null) return mine;
            }
            return seasons[0];
        }

        /// <summary>
        /// A season's list: the library's episodes in their order, each aired one it is missing placed before the
        /// first episode numbered after it. Each slot is either an episode the library has or a missing one.
        /// </summary>
        public static List<TitleSlot> Slots(IList<TitleCard> have, IList<TitleMissingEpisode> gaps)
        {
            have = have ?? new List<TitleCard>();
            var numbers = new HashSet<int>(have.Where(e => e.EpisodeNumber != null).Select(e => e.EpisodeNumber.Value));
            var pending = new Queue<TitleMissingEpisode>((gaps ?? new List<TitleMissingEpisode>()).Where(g => !numbers.Contains(g.Episode)).OrderBy(g => g.Episode));
            var slots = new List<TitleSlot>();
            foreach (var e in have)
            {
                if (e.EpisodeNumber != null)
                    while (pending.Count > 0 && pending.Peek().Episode < e.EpisodeNumber.Value)
                        slots.Add(new TitleSlot { Gap = pending.Dequeue() });
                slots.Add(new TitleSlot { Episode = e });
            }
            while (pending.Count > 0) slots.Add(new TitleSlot { Gap = pending.Dequeue() });
            return slots;
        }

        // ---- text ----

        /// <summary>7_860_000 gives "2h 11m"; 1_500_000 gives "25m"; null when unknown.</summary>
        public static string Runtime(long? ms)
        {
            if (ms == null || ms <= 0) return null;
            var mins = (int)(ms.Value / 60000);
            if (mins >= 60)
            {
                var h = mins / 60;
                var m = mins % 60;
                return m == 0 ? h + "h" : h + "h " + m + "m";
            }
            return mins + "m";
        }

        /// <summary>"14 min left" from duration and position, or null.</summary>
        public static string Left(long? durationMs, long? positionMs)
        {
            if (durationMs == null || positionMs == null || durationMs <= 0) return null;
            var mins = Math.Max(1L, (durationMs.Value - positionMs.Value + 59999) / 60000);
            return mins + " min left";
        }

        /// <summary>"2 seasons", "1 season".</summary>
        public static string Seasons(int n) => n + (n == 1 ? " season" : " seasons");

        /// <summary>"10 episodes", "1 episode".</summary>
        public static string Episodes(int n) => n + (n == 1 ? " episode" : " episodes");

        /// <summary>The line under the title: year, age rating, runtime, seasons, episodes, up to three genres.</summary>
        public static string MetaLine(TitleDetail d)
        {
            var parts = new List<string>();
            if (d.Year != null) parts.Add(d.Year.Value.ToString(CultureInfo.InvariantCulture));
            var cert = Certification(d.Certifications);
            if (cert != null) parts.Add(cert);
            var rt = Runtime(d.RuntimeMs);
            if (rt != null) parts.Add(rt);
            if (d.SeasonCount != null) parts.Add(Seasons(d.SeasonCount.Value));
            if (d.EpisodeCount != null) parts.Add(Episodes(d.EpisodeCount.Value));
            var genres = string.Join(", ", d.Genres.Take(3));
            if (!string.IsNullOrWhiteSpace(genres)) parts.Add(genres);
            return string.Join(" · ", parts);
        }

        /// <summary>An episode row's second line: runtime, TMDB score, Ready, time left.</summary>
        public static string EpisodeSubline(TitleCard ep)
        {
            var parts = new List<string>();
            var rt = Runtime(ep.DurationMs);
            if (rt != null) parts.Add(rt);
            if (ep.Rating != null) parts.Add("★ " + ep.Rating.Value.ToString("0.0", CultureInfo.InvariantCulture));
            if (ep.Ready) parts.Add("Ready");
            if (!ep.Watched)
            {
                var left = Left(ep.DurationMs, ep.PositionMs);
                if (left != null) parts.Add(left);
            }
            return string.Join(" · ", parts);
        }

        /// <summary>The line under an episode with what this profile did to it: "✓ Watched · ♥ · ★★★★ · 50m · Ready".</summary>
        public static string EpisodeState(TitleCard ep, bool loved, int stars)
        {
            var parts = new List<string>();
            if (ep.Watched) parts.Add("✓ Watched");
            if (loved) parts.Add("♥");
            if (stars > 0) parts.Add("You: " + new string('★', stars));
            var line = EpisodeSubline(ep);
            if (line.Length > 0) parts.Add(line);
            return string.Join(" · ", parts);
        }

        /// <summary>The episode's heading: "S02 E05  Title".</summary>
        public static string EpisodeHeading(TitleCard ep) =>
            string.Join("  ", new[] { ep.Code, ep.Title }.Where(s => !string.IsNullOrEmpty(s)));

        // ---- stars ----

        /// <summary>1-10 rating to 0-5 stars.</summary>
        public static int StarsOf(int? rating) => rating == null ? 0 : (rating.Value + 1) / 2;

        public static int RatingOfStars(int stars) => stars * 2;

        public static string StarText(int stars) => new string('★', Math.Max(0, Math.Min(5, stars))) + new string('☆', 5 - Math.Max(0, Math.Min(5, stars)));

        // ---- versions ----

        /// <summary>"4K HDR10 · Remux · Atmos · 58.2 GB" for a picker row.</summary>
        public static string VersionText(TitleVersion v) => v.Label + " · " + VersionLogic.Bytes(v.Size, 1);

        /// <summary>The version the server plays by default, else the first (they come best first).</summary>
        public static TitleVersion DefaultVersion(IList<TitleVersion> versions) =>
            versions.FirstOrDefault(v => v.Preferred) ?? versions.FirstOrDefault();

        /// <summary>The picked file when it is still one of the versions, else the default one.</summary>
        public static TitleVersion ResolveVersion(IList<TitleVersion> versions, string picked) =>
            versions.FirstOrDefault(v => v.FileId == picked) ?? DefaultVersion(versions);

        public static string EditionName(string edition) => edition ?? "Standard";

        public static List<TitleVersionGroup> GroupByEdition(IList<TitleVersion> versions) =>
            versions.Select(v => v.Edition).Distinct()
                .Select(e => new TitleVersionGroup { Edition = e, Versions = versions.Where(v => v.Edition == e).ToList() }).ToList();

        /// <summary>Only a version that is not the server's default needs to be sent to the player; null otherwise.</summary>
        public static string FileToSend(IList<TitleVersion> versions, string picked)
        {
            if (versions == null || versions.Count < 2) return null;
            var chosen = ResolveVersion(versions, picked);
            var def = DefaultVersion(versions);
            return chosen != null && def != null && chosen.FileId != def.FileId ? chosen.FileId : null;
        }

        // ---- "Report a problem" and "More": what a button applies to ----

        /// <summary>What "More" and "Report a problem" can apply to: the title itself, or the chosen season and the whole show.</summary>
        public static List<KeyValuePair<string, string>> Targets(TitleDetail d, string selectedSeasonId)
        {
            var list = new List<KeyValuePair<string, string>>();
            switch (d.Kind)
            {
                case "movie": list.Add(new KeyValuePair<string, string>(d.Id, "this film")); break;
                case "episode": list.Add(new KeyValuePair<string, string>(d.Id, "this episode")); break;
                default:
                    var s = d.Seasons.FirstOrDefault(x => x.Id == selectedSeasonId);
                    if (s != null) list.Add(new KeyValuePair<string, string>(s.Id, s.Number != null ? "season " + s.Number : "this season"));
                    list.Add(new KeyValuePair<string, string>(d.Id, "the whole show"));
                    break;
            }
            return list;
        }

        public static string Capitalise(string s) => string.IsNullOrEmpty(s) ? s : char.ToUpperInvariant(s[0]) + s.Substring(1);

        // ---- requests ----

        /// <summary>Labels for Seerr's status and the request status.</summary>
        public static string RequestStatusLabel(string status)
        {
            switch (status)
            {
                case "none": return "Not requested";
                case "pending": return "Waiting for approval";
                case "processing":
                case "sent": return "Downloading";
                case "searching": return "Searching";
                case "partial": return "Partly available";
                case "available": return "Available";
                case "approved": return "Approved";
                case "declined": return "Declined";
                case "failed": return "Not found yet";
                default: return Capitalise(status ?? "");
            }
        }

        static List<TitleOpenRequest> WholeOpen(IEnumerable<TitleOpenRequest> requests, bool isShow) =>
            requests.Where(r => r.Status != "declined" && (!isShow || r.WholeTitle)).ToList();

        /// <summary>What the open requests say about the whole title: "mine", "others" or null.</summary>
        public static string RequestedBy(IEnumerable<TitleOpenRequest> requests, bool isShow)
        {
            var whole = WholeOpen(requests, isShow);
            if (whole.Any(r => r.Mine)) return "mine";
            return whole.Count > 0 ? "others" : null;
        }

        /// <summary>The real status (pending, searching, sent...) of the open request for the whole title: yours first, else anyone's.</summary>
        public static string RequestStatus(IEnumerable<TitleOpenRequest> requests, bool isShow)
        {
            var whole = WholeOpen(requests, isShow);
            return (whole.FirstOrDefault(r => r.Mine) ?? whole.FirstOrDefault())?.Status;
        }

        // ---- a title the library doesn't have ----

        public static string ImdbUrl(string id) => "https://www.imdb.com/title/" + id + "/";

        /// <summary>"Season 2" when TMDB has no name, else its name.</summary>
        public static string SeasonName(TmdbSeason s) => !string.IsNullOrWhiteSpace(s.Name) ? s.Name : "Season " + s.Number;

        /// <summary>The certification to show: this country's, else US, GB, else any.</summary>
        public static string Certification(IDictionary<string, string> certs, string country = null)
        {
            if (certs == null) return null;
            foreach (var c in new[] { (country ?? CurrentCountry()).ToUpperInvariant(), "US", "GB" })
                if (certs.TryGetValue(c, out var v) && !string.IsNullOrWhiteSpace(v)) return v;
            return certs.Values.FirstOrDefault(v => !string.IsNullOrWhiteSpace(v));
        }

        static string CurrentCountry()
        {
            try { return RegionInfo.CurrentRegion.TwoLetterISORegionName; }
            catch (Exception) { return "US"; }
        }

        static readonly Dictionary<string, string> Languages = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
        {
            { "en", "English" }, { "es", "Spanish" }, { "fr", "French" }, { "de", "German" }, { "it", "Italian" }, { "pt", "Portuguese" },
            { "nl", "Dutch" }, { "sv", "Swedish" }, { "da", "Danish" }, { "no", "Norwegian" }, { "nb", "Norwegian" }, { "fi", "Finnish" },
            { "pl", "Polish" }, { "cs", "Czech" }, { "ru", "Russian" }, { "uk", "Ukrainian" }, { "tr", "Turkish" }, { "el", "Greek" },
            { "he", "Hebrew" }, { "ar", "Arabic" }, { "hi", "Hindi" }, { "ja", "Japanese" }, { "ko", "Korean" }, { "zh", "Chinese" },
            { "th", "Thai" }, { "id", "Indonesian" }, { "hu", "Hungarian" }, { "ro", "Romanian" }, { "cn", "Cantonese" }, { "la", "Latin" },
        };

        static readonly Dictionary<string, string> Countries = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
        {
            { "US", "United States" }, { "GB", "United Kingdom" }, { "CA", "Canada" }, { "AU", "Australia" }, { "NZ", "New Zealand" },
            { "IE", "Ireland" }, { "DE", "Germany" }, { "FR", "France" }, { "ES", "Spain" }, { "IT", "Italy" }, { "NL", "Netherlands" },
            { "BE", "Belgium" }, { "SE", "Sweden" }, { "NO", "Norway" }, { "DK", "Denmark" }, { "FI", "Finland" }, { "PL", "Poland" },
            { "RU", "Russia" }, { "JP", "Japan" }, { "KR", "South Korea" }, { "CN", "China" }, { "HK", "Hong Kong" }, { "TW", "Taiwan" },
            { "IN", "India" }, { "MX", "Mexico" }, { "BR", "Brazil" }, { "AR", "Argentina" }, { "TR", "Turkey" }, { "ZA", "South Africa" },
        };

        public static string LanguageName(string code)
        {
            if (string.IsNullOrWhiteSpace(code)) return "";
            if (Languages.TryGetValue(code.Trim(), out var name)) return name;
            try
            {
                var n = CultureInfo.GetCultureInfo(code.Trim()).EnglishName;
                var paren = n.IndexOf(" (", StringComparison.Ordinal);
                if (paren > 0) n = n.Substring(0, paren);
                if (!string.IsNullOrWhiteSpace(n) && !n.StartsWith("Unknown", StringComparison.OrdinalIgnoreCase) && !n.StartsWith("Invariant", StringComparison.OrdinalIgnoreCase)) return n;
            }
            catch (Exception) { }
            return code.ToUpperInvariant();
        }

        public static string CountryName(string code)
        {
            if (string.IsNullOrWhiteSpace(code)) return "";
            if (Countries.TryGetValue(code.Trim(), out var name)) return name;
            try { return new RegionInfo(code.Trim()).EnglishName; }
            catch (Exception) { return code.ToUpperInvariant(); }
        }

        /// <summary>The facts worth a row, label to value, in reading order; empty rows left out.</summary>
        public static List<KeyValuePair<string, string>> FactRows(TitleFacts f)
        {
            var rows = new List<KeyValuePair<string, string>>();
            if (f == null) return rows;
            void Add(string label, string value) => rows.Add(new KeyValuePair<string, string>(label, value));
            if (!string.IsNullOrWhiteSpace(f.Status)) Add("Status", f.Status);
            if (f.Networks.Count > 0) Add("Network", string.Join(", ", f.Networks));
            if (f.Studios.Count > 0) Add("Studio", string.Join(", ", f.Studios));
            if (!string.IsNullOrWhiteSpace(f.OriginalLanguage)) Add("Original language", LanguageName(f.OriginalLanguage));
            if (f.SpokenLanguages.Count > 0) Add("Spoken languages", string.Join(", ", f.SpokenLanguages.Select(LanguageName)));
            if (f.Countries.Count > 0) Add("Country", string.Join(", ", f.Countries.Select(CountryName)));
            return rows;
        }

        /// <summary>The "About" rows of a TMDB page: original title, dates, episodes, the facts and keywords.</summary>
        public static List<KeyValuePair<string, string>> AboutRows(TmdbTitle t)
        {
            var rows = new List<KeyValuePair<string, string>>();
            void Add(string label, string value) => rows.Add(new KeyValuePair<string, string>(label, value));
            if (!string.IsNullOrWhiteSpace(t.OriginalTitle)) Add("Original title", t.OriginalTitle);
            if (!string.IsNullOrWhiteSpace(t.FirstAired)) Add(t.IsShow ? "First aired" : "Released", t.FirstAired);
            if (t.IsShow && !string.IsNullOrWhiteSpace(t.LastAired)) Add("Last aired", t.LastAired);
            if (t.IsShow && t.EpisodeCount > 0) Add("Episodes", t.EpisodeCount.Value.ToString(CultureInfo.InvariantCulture));
            rows.AddRange(FactRows(t.Facts));
            if (t.Keywords.Count > 0) Add("Keywords", string.Join(", ", t.Keywords.Take(8)));
            return rows;
        }

        /// <summary>The line under a TMDB page's title: year, certification, runtime, seasons, genres.</summary>
        public static string TmdbMetaLine(TmdbTitle t, string country = null)
        {
            var parts = new List<string>();
            if (t.Year != null) parts.Add(t.Year.Value.ToString(CultureInfo.InvariantCulture));
            var cert = Certification(t.Certifications, country);
            if (cert != null) parts.Add(cert);
            var rt = Runtime(t.RuntimeMs);
            if (rt != null) parts.Add(rt);
            if (t.IsShow && t.SeasonCount > 0) parts.Add(Seasons(t.SeasonCount.Value));
            var genres = string.Join(", ", t.Genres.Take(3));
            if (!string.IsNullOrWhiteSpace(genres)) parts.Add(genres);
            return string.Join(" · ", parts);
        }
    }

    /// <summary>
    /// Where a title that isn't in the library stands for this person, and what the page offers (the same words as
    /// the web app's lib/chartRequest.ts and Android's ChartRequestState).
    /// </summary>
    public sealed class TmdbRequestState
    {
        public enum Who { Mine, Others, None }

        public Who Requested { get; set; }
        public bool OnList { get; set; }
        public string Primary { get; set; }
        public bool PrimaryDone { get; set; }
        public string Status { get; set; }

        /// <param name="requestedBy">"mine", "others" or null (what the open requests say).</param>
        /// <param name="created">What Request just answered ("watching": someone else had asked, so it went on the list).</param>
        /// <param name="onList">Whether it is on this profile's list.</param>
        /// <param name="requestStatus">The open request's real status, so the page says where it is.</param>
        public static TmdbRequestState Of(string mediaType, string requestedBy, bool onList, string created = null, string requestStatus = null)
        {
            var real = requestStatus ?? (created != "watching" ? created : null);
            var where = real == null ? null : TitleLogic.RequestStatusLabel(real);
            Who r;
            if (requestedBy == "mine" || (created != null && created != "watching")) r = Who.Mine;
            else if (requestedBy == "others" || created == "watching") r = Who.Others;
            else r = Who.None;

            if (r == Who.Mine)
                return new TmdbRequestState { Requested = r, OnList = onList, Primary = "Requested", PrimaryDone = true, Status = where ?? "Requested: you'll be told when it's ready" };
            if (r == Who.Others && onList)
                return new TmdbRequestState
                {
                    Requested = r, OnList = onList, Primary = "Requested · You'll be told", PrimaryDone = true,
                    Status = where != null ? "Requested by someone else: " + where : "Requested by someone else: you'll be told when it's ready",
                };
            if (r == Who.Others)
                return new TmdbRequestState { Requested = r, OnList = onList, Primary = "Requested · Notify me", PrimaryDone = false, Status = "Requested by someone else" };
            return new TmdbRequestState
            {
                Requested = r, OnList = onList, Primary = mediaType == "tv" ? "Request all seasons" : "Request", PrimaryDone = false,
                Status = onList ? "On your list: you'll be told when it's here" : "Not in your library yet",
            };
        }
    }
}
