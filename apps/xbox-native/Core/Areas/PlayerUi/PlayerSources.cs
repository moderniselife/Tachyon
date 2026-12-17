// What the one player needs to play something that is not a title from the library: a YouTube video (also a title's trailer)
// and an audiobook. The player screen and its engine only draw and play; what a video or a book looks like to the player
// (heading, subheading, chapters, where "next chapter" goes, when to report) is decided here, with no UI and no network.
// Ported from YouTubePlayerScreen (apps/android .../ui/YouTube.kt) and playBook (.../ui/AudioHub.kt).
using System;
using System.Collections.Generic;
using System.Linq;
using Tachyon.Core.Playback;

namespace Tachyon.Core.PlayerUi
{
    public static class PlayerSources
    {
        public const string KindYouTube = "youtube";
        public const string KindAudiobook = "audiobook";

        /// <summary>The player's view of a YouTube video: its title, and the channel as the line under it.</summary>
        public static PlayItem YouTubeItem(YouTubePlay p)
        {
            var v = p == null ? null : p.Video;
            return new PlayItem
            {
                Id = v == null ? "" : v.Id,
                Kind = KindYouTube,
                Title = v == null ? "" : (v.Title ?? ""),
                Code = v == null ? null : v.Channel,
                DurationMs = p == null ? null : p.DurationMs,
            };
        }

        /// <summary>The player's view of an audiobook: its title, and the author as the line under it.</summary>
        public static PlayItem BookItem(BookDetail b, long totalMs)
        {
            return new PlayItem { Id = b.Id, Kind = KindAudiobook, Title = b.Title ?? "", Code = b.Author, DurationMs = totalMs > 0 ? (long?)totalMs : null };
        }

        /// <summary>The length of the whole book: what the server says, else the parts added up.</summary>
        public static long BookTotal(BookDetail b, IList<BookPart> parts)
        {
            if (b != null && b.DurationMs.HasValue && b.DurationMs.Value > 0) return b.DurationMs.Value;
            return parts == null ? 0 : parts.Sum(p => p.DurationMs);
        }

        /// <summary>A book's chapters as the player's chapters (menu, scrub bar ticks). Each ends where the next begins.</summary>
        public static List<Chapter> BookChapters(BookDetail b, long totalMs)
        {
            var list = new List<Chapter>();
            if (b == null || b.Chapters == null) return list;
            var ordered = b.Chapters.OrderBy(c => c.StartMs).ToList();
            for (var i = 0; i < ordered.Count; i++)
            {
                var end = ordered[i].EndMs ?? (i + 1 < ordered.Count ? ordered[i + 1].StartMs : totalMs);
                list.Add(new Chapter { StartMs = ordered[i].StartMs, EndMs = end, Title = ordered[i].Title });
            }
            return list;
        }

        /// <summary>The line under the heading: the current chapter's name for a book that has them, else the channel or author.</summary>
        public static string Subheading(PlayItem item, IList<Chapter> chapters, long positionMs)
        {
            if (item == null) return "";
            if (item.Kind == KindAudiobook && chapters != null && chapters.Count > 0)
            {
                var i = ChapterLogic.At(chapters, positionMs);
                if (i < 0) i = 0;
                if (!string.IsNullOrWhiteSpace(chapters[i].Title)) return chapters[i].Title.Trim();
            }
            return item.Code ?? "";
        }

        /// <summary>
        /// Where the previous (-1) or next (+1) chapter button goes in the whole book, in ms; null when there is nowhere to go.
        /// Previous goes to the start of the chapter when more than 3 s into it. A book with no chapters steps by its audio files.
        /// </summary>
        public static long? ChapterTarget(IList<BookPart> parts, IList<BookChapter> chapters, long at, int direction)
        {
            if (chapters == null || chapters.Count == 0)
            {
                if (parts == null || parts.Count == 0) return null;
                int i; long off;
                BookLogic.Locate(parts, at, out i, out off);
                var to = direction < 0 && off > 3000 ? i : i + direction;
                if (to >= 0 && to < parts.Count) return parts[to].StartMs;
                return direction < 0 ? (long?)0 : null;
            }
            var ordered = chapters.OrderBy(c => c.StartMs).ToList();
            var current = ordered.LastOrDefault(c => c.StartMs <= at) ?? ordered[0];
            var idx = ordered.IndexOf(current);
            if (direction < 0) return at - current.StartMs > 3000 || idx == 0 ? current.StartMs : ordered[idx - 1].StartMs;
            return idx + 1 < ordered.Count ? (long?)ordered[idx + 1].StartMs : null;
        }
    }
}
