using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Tachyon.Core
{
    /// <summary>One book in a library grid (BookCard in Android's Models2.kt). Kind: ebook, comic or audiobook.</summary>
    public sealed class BookCard
    {
        public string Id { get; set; } = "";
        public string Kind { get; set; } = "ebook";
        public string Title { get; set; } = "";
        public string Author { get; set; }
        public string Series { get; set; }
        public double? SeriesIndex { get; set; }
        public string Format { get; set; } = "";
        public int? Year { get; set; }
        public int? Pages { get; set; }
        public long? DurationMs { get; set; }
        public Art Art { get; set; } = new Art();
        public string Meta { get; set; } = "";
        public double? Progress { get; set; }
        public bool Finished { get; set; }
    }

    public sealed class BookChapter
    {
        public int Index { get; set; }
        public string Title { get; set; } = "";
        public long StartMs { get; set; }
        public long? EndMs { get; set; }
    }

    /// <summary>One audio file of an audiobook; StartMs is where it begins in the whole book.</summary>
    public sealed class BookPart
    {
        public int Index { get; set; }
        public string Title { get; set; } = "";
        public long DurationMs { get; set; }
        public long StartMs { get; set; }
        public string Url { get; set; } = "";
        public string Mime { get; set; } = "audio/mpeg";
    }

    /// <summary>Where this profile left off: milliseconds for an audiobook, a reader's own position text for an ebook.</summary>
    public sealed class BookResume
    {
        public string Position { get; set; } = "";
        public double Percent { get; set; }
        public bool Finished { get; set; }
        public string UpdatedAt { get; set; } = "";
    }

    public sealed class BookDetail
    {
        public string Id { get; set; } = "";
        public string Kind { get; set; } = "ebook";
        public string Title { get; set; } = "";
        public string Author { get; set; }
        public string Series { get; set; }
        public double? SeriesIndex { get; set; }
        public string Format { get; set; } = "";
        public int? Year { get; set; }
        public int? Pages { get; set; }
        public long? DurationMs { get; set; }
        public Art Art { get; set; } = new Art();
        public string Meta { get; set; } = "";
        public double? Progress { get; set; }
        public bool Finished { get; set; }
        public string Description { get; set; }
        /// <summary>The description with its formatting (newer servers); null when plain.</summary>
        [Newtonsoft.Json.JsonConverter(typeof(LenientRichConverter))]
        public List<RichBlock> DescriptionRich { get; set; }
        public string Publisher { get; set; }
        public string Language { get; set; }
        public string Isbn { get; set; }
        public string FileUrl { get; set; }
        public string Mime { get; set; } = "";
        public string PagesUrl { get; set; }
        public List<BookChapter> Chapters { get; set; } = new List<BookChapter>();
        public List<BookPart> Parts { get; set; } = new List<BookPart>();
        public BookResume Resume { get; set; }
    }

    /// <summary>What a book screen works out from the server's book: parts, places, chapters, the reader's address and wording.</summary>
    public static class BookLogic
    {
        /// <summary>The kind chips on the grid: key (null is all) and label.</summary>
        public static readonly KeyValuePair<string, string>[] Kinds =
        {
            new KeyValuePair<string, string>("all", "All"),
            new KeyValuePair<string, string>("ebook", "Ebooks"),
            new KeyValuePair<string, string>("comic", "Comics"),
            new KeyValuePair<string, string>("audiobook", "Audiobooks"),
        };

        /// <summary>How often a playing audiobook saves its place.</summary>
        public const long SaveEveryMs = 15000;

        /// <summary>The query value for a chip: "all" asks for every kind.</summary>
        public static string KindQuery(string chip) => string.IsNullOrEmpty(chip) || chip == "all" ? null : chip;

        public static bool IsAudio(string kind) => kind == "audiobook";

        /// <summary>A book as the poster grid's card (the grid shows titles; the author stands where a year would).</summary>
        public static TitleCard AsCard(BookCard b) => new TitleCard
        {
            Id = b.Id,
            Kind = "book",
            Title = b.Title ?? "",
            Meta = !string.IsNullOrWhiteSpace(b.Author) ? b.Author : (b.Meta ?? ""),
            Art = b.Art ?? new Art(),
            Progress = b.Progress.HasValue && b.Progress.Value > 0 && !b.Finished ? b.Progress : null,
        };

        public static Page<TitleCard> AsCards(Page<BookCard> page)
        {
            var cards = new Page<TitleCard> { NextCursor = page == null ? null : page.NextCursor };
            if (page != null) foreach (var b in page.Items) cards.Items.Add(AsCard(b));
            return cards;
        }

        /// <summary>"Series #3" (a whole number is shown without decimals).</summary>
        public static string SeriesLine(BookDetail b)
        {
            if (b == null || string.IsNullOrWhiteSpace(b.Series)) return null;
            if (!b.SeriesIndex.HasValue) return b.Series;
            var i = b.SeriesIndex.Value;
            var n = Math.Abs(i - Math.Round(i)) < 0.0001 ? ((long)Math.Round(i)).ToString(CultureInfo.InvariantCulture) : i.ToString("0.##", CultureInfo.InvariantCulture);
            return b.Series + " #" + n;
        }

        /// <summary>"EPUB · 2019 · 412 pages · 11 h 5 min".</summary>
        public static string FactsLine(BookDetail b)
        {
            var parts = new List<string>();
            if (!string.IsNullOrWhiteSpace(b.Format)) parts.Add(b.Format.ToUpperInvariant());
            if (b.Year.HasValue) parts.Add(b.Year.Value.ToString(CultureInfo.InvariantCulture));
            if (b.Pages.HasValue) parts.Add(b.Pages.Value.ToString(CultureInfo.InvariantCulture) + " pages");
            var len = Runtime(b.DurationMs);
            if (len != null) parts.Add(len);
            return string.Join(" · ", parts);
        }

        /// <summary>"11 h 5 min", "42 min"; null when there is no length.</summary>
        public static string Runtime(long? ms)
        {
            if (!ms.HasValue || ms.Value <= 0) return null;
            var minutes = (int)Math.Round(ms.Value / 60000.0);
            if (minutes < 1) minutes = 1;
            var h = minutes / 60;
            var m = minutes % 60;
            if (h == 0) return m + " min";
            return m == 0 ? h + " h" : h + " h " + m + " min";
        }

        /// <summary>"Finished", "37% complete" or null.</summary>
        public static string ProgressLine(BookDetail b)
        {
            if (b.Finished) return "Finished";
            if (b.Progress.HasValue && b.Progress.Value > 0) return ((int)(b.Progress.Value * 100)).ToString(CultureInfo.InvariantCulture) + "% complete";
            return null;
        }

        /// <summary>"N chapters" for an audiobook, null otherwise.</summary>
        public static string ChaptersLine(BookDetail b) =>
            IsAudio(b.Kind) && b.Chapters.Count > 0 ? b.Chapters.Count.ToString(CultureInfo.InvariantCulture) + (b.Chapters.Count == 1 ? " chapter" : " chapters") : null;

        // ---- audiobooks ----

        /// <summary>The audio files of an audiobook: its parts, or the single file as one part.</summary>
        public static List<BookPart> Parts(BookDetail b)
        {
            if (b.Parts != null && b.Parts.Count > 0) return b.Parts.OrderBy(p => p.Index).ToList();
            if (!string.IsNullOrEmpty(b.FileUrl))
                return new List<BookPart> { new BookPart { Index = 0, Title = b.Title, DurationMs = b.DurationMs ?? 0, StartMs = 0, Url = b.FileUrl, Mime = string.IsNullOrEmpty(b.Mime) ? "audio/mp4" : b.Mime } };
            return new List<BookPart>();
        }

        /// <summary>Which part a place in the whole book falls in, and how far into that part.</summary>
        public static void Locate(IList<BookPart> parts, long globalMs, out int index, out long offsetMs)
        {
            if (parts == null || parts.Count == 0) { index = 0; offsetMs = Math.Max(0, globalMs); return; }
            index = 0;
            for (var i = 0; i < parts.Count; i++) if (parts[i].StartMs <= globalMs) index = i;
            offsetMs = Math.Min(Math.Max(0, globalMs - parts[index].StartMs), Math.Max(0, parts[index].DurationMs));
        }

        /// <summary>A place inside one part as a place in the whole book.</summary>
        public static long Global(IList<BookPart> parts, int partIndex, long offsetMs) =>
            (parts != null && partIndex >= 0 && partIndex < parts.Count ? parts[partIndex].StartMs : 0) + offsetMs;

        /// <summary>The chapter playing at a place in the whole book (the first when before them all); null with no chapters.</summary>
        public static BookChapter ChapterAt(IList<BookChapter> chapters, long globalMs)
        {
            if (chapters == null || chapters.Count == 0) return null;
            BookChapter found = null;
            foreach (var c in chapters) if (c.StartMs <= globalMs) found = c;
            return found ?? chapters[0];
        }

        /// <summary>Where to resume: the saved milliseconds, unless finished or the position is not a number (an ebook's place).</summary>
        public static long ResumeMs(BookDetail b)
        {
            var r = b.Resume;
            if (r == null || r.Finished) return 0;
            return long.TryParse(r.Position, NumberStyles.None, CultureInfo.InvariantCulture, out var ms) ? ms : 0;
        }

        public static double Percent(long globalMs, long? durationMs) =>
            !durationMs.HasValue || durationMs.Value <= 0 ? 0.0 : Math.Min(1.0, Math.Max(0.0, (double)globalMs / durationMs.Value));

        /// <summary>True when a playing audiobook should save its place now (every 15 s).</summary>
        public static bool SaveDue(long nowMs, long lastSaveMs, bool playing) => playing && nowMs - lastSaveMs >= SaveEveryMs;

        // ---- reading ----

        /// <summary>
        /// The web reader's address with the session in the fragment: <c>{server}/read/{id}#handoff={token}&amp;profile={id}</c>.
        /// A fragment never reaches the server or its logs; the web app takes it and clears it. The server is the person's own.
        /// </summary>
        public static string ReaderUrl(string baseUrl, string bookId, string token, string profileId)
        {
            var root = (baseUrl ?? "").TrimEnd('/') + "/read/" + Uri.EscapeDataString(bookId ?? "");
            if (string.IsNullOrEmpty(token)) return root;
            var frag = "handoff=" + Uri.EscapeDataString(token);
            if (!string.IsNullOrEmpty(profileId)) frag += "&profile=" + Uri.EscapeDataString(profileId);
            return root + "#" + frag;
        }
    }
}
