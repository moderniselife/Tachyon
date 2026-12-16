using System;
using System.Collections.Generic;
using System.Globalization;

namespace Tachyon.Core
{
    /// <summary>One photo in a library's timeline (PhotoCard in Android's Models2.kt).</summary>
    public sealed class PhotoCard
    {
        public string Id { get; set; } = "";
        /// <summary>When it was taken, "2024-05-17T10:00:00Z"; blank when the server has no date yet.</summary>
        public string TakenAt { get; set; } = "";
        public bool TakenExif { get; set; } = true;
        public int? Width { get; set; }
        public int? Height { get; set; }
        public string Folder { get; set; } = "";
        public string Name { get; set; } = "";
        /// <summary>The server's address of the small picture.</summary>
        public string Thumb { get; set; } = "";
    }

    /// <summary>Photo timeline helpers (PhotoLogic in Android's Logic2.kt) and the slideshow's rules.</summary>
    public static class PhotoLogic
    {
        static readonly string[] Months =
            { "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December" };

        /// <summary>How long a slideshow shows each photo.</summary>
        public const int SlideshowMs = 5000;

        /// <summary>"2024-05-17T10:00:00Z" becomes "2024-05"; blank when the date is unusable.</summary>
        public static string MonthKey(string takenAt)
        {
            if (string.IsNullOrEmpty(takenAt) || takenAt.Length < 7) return "";
            var k = takenAt.Substring(0, 7);
            for (var i = 0; i < 7; i++)
            {
                if (i == 4) { if (k[i] != '-') return ""; }
                else if (k[i] < '0' || k[i] > '9') return "";
            }
            return k;
        }

        /// <summary>"2024-05" becomes "May 2024"; blank is "Undated".</summary>
        public static string MonthLabel(string key)
        {
            if (string.IsNullOrEmpty(key)) return "Undated";
            if (key.Length < 7 || !int.TryParse(key.Substring(5, 2), NumberStyles.None, CultureInfo.InvariantCulture, out var m) || m < 1 || m > 12) return key;
            return Months[m - 1] + " " + key.Substring(0, 4);
        }

        /// <summary>The index of the first photo of each month, with the month's name, so a grid can put a heading above it.</summary>
        public static Dictionary<int, string> Headers(IList<PhotoCard> photos)
        {
            var map = new Dictionary<int, string>();
            string last = null;
            for (var i = 0; i < photos.Count; i++)
            {
                var k = MonthKey(photos[i].TakenAt);
                if (k != last) { map[i] = MonthLabel(k); last = k; }
            }
            return map;
        }

        /// <summary>A screen-sized upright JPEG for the viewer.</summary>
        public static string LargeUrl(string id) => "/api/v1/photos/" + Uri.EscapeDataString(id ?? "") + "/image?w=1920";

        /// <summary>The line under the picture in the viewer: the day, the folder and "3 / 120".</summary>
        public static string Caption(PhotoCard p, int index, int count)
        {
            var parts = new List<string>();
            if (p != null && !string.IsNullOrEmpty(p.TakenAt) && p.TakenAt.Length >= 10 && MonthKey(p.TakenAt) != "") parts.Add(p.TakenAt.Substring(0, 10));
            if (p != null && !string.IsNullOrEmpty(p.Folder)) parts.Add(p.Folder);
            parts.Add((index + 1).ToString(CultureInfo.InvariantCulture) + " / " + count.ToString(CultureInfo.InvariantCulture));
            return string.Join("  ·  ", parts);
        }

        /// <summary>Next or previous photo, stopping at either end.</summary>
        public static int Step(int index, int delta, int count)
        {
            if (count <= 0) return 0;
            var i = index + delta;
            return i < 0 ? 0 : i > count - 1 ? count - 1 : i;
        }

        /// <summary>
        /// Where a slideshow goes after <paramref name="index"/>: the next photo; at the last one it goes back to the first once
        /// everything is loaded (<paramref name="allLoaded"/>), else it stays and waits for the next page.
        /// </summary>
        public static int SlideshowNext(int index, int count, bool allLoaded)
        {
            if (count <= 0) return 0;
            if (index + 1 < count) return index + 1;
            return allLoaded ? 0 : index;
        }
    }
}
