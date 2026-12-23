using System;
using System.Collections.Generic;

namespace Tachyon.Core.Playback
{
    /// <summary>
    /// What each Xbox decodes, from Microsoft's lists (learn.microsoft.com: "Supported technologies on Xbox" and "Supported codecs").
    /// A fixed list, because asking the console (CodecQuery) ends the app at once with an error nothing can catch:
    /// https://github.com/microsoft/Media-App-Samples-for-Xbox/issues/6
    /// </summary>
    public static class ConsoleCodecs
    {
        /// <param name="model">What the console calls itself: "Xbox One", "Xbox One S", "Xbox One X", "Xbox Series X", "Xbox Series S".</param>
        public static List<string> Video(string model)
        {
            var m = (model ?? "").ToLowerInvariant();
            var series = m.Contains("series");
            var oneX = m.Contains("one x");
            var firstOne = m.Contains("one") && !oneX && !m.Contains("one s");
            var v = new List<string> { "h264", "mpeg2" };
            if (!firstOne) v.Add("hevc");           // every console but the first; a name we don't know is a newer one
            if (series || oneX) v.Add("vp9");
            return v;
        }

        /// <summary>The same on every console. E-AC-3 is not in Microsoft's list, so the server converts it rather than risk silence.</summary>
        public static List<string> Audio() => new List<string> { "aac", "mp3", "pcm", "ac3", "flac" };
    }
}
