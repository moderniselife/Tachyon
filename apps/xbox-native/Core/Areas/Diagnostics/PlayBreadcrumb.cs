using System;
using System.Text;
using Tachyon.Core.Playback;

namespace Tachyon.Core.Diagnostics
{
    /// <summary>
    /// What the app was doing when it was last seen playing. The console can end the app with no error at all (a decoder or the
    /// memory limit takes the whole process), so nothing can be written at that moment: the app notes this line when playback starts,
    /// and the next start reports it if the last run never said goodbye (see RunMarker).
    /// </summary>
    public static class PlayBreadcrumb
    {
        public const string Prefix = "playing";

        /// <summary>One line: how the file reaches the player and what is in it. No address, no token, no title.</summary>
        public static string Describe(PlaySession s, bool hls, long positionMs, DateTime atUtc)
        {
            var b = new StringBuilder(Prefix);
            b.Append(" method=").Append(Clean(s?.Method));
            b.Append(" stream=").Append(hls ? "hls" : "file");
            b.Append(" container=").Append(Clean(s?.Container));
            b.Append(" mime=").Append(Clean(s?.Mime));
            var v = s?.Video;
            if (v != null)
            {
                b.Append(" video=").Append(Clean(v.Codec));
                if (v.Width.HasValue && v.Height.HasValue) b.Append(' ').Append(v.Width).Append('x').Append(v.Height);
                if (v.BitrateKbps.HasValue) b.Append(' ').Append(v.BitrateKbps).Append("kbps");
            }
            if (s?.Tracks != null)
                foreach (var t in s.Tracks)
                    if (t.Type == "audio") { b.Append(" audio=").Append(Clean(t.Codec)); break; }
            if (s?.Reasons != null && s.Reasons.Count > 0) b.Append(" why=").Append(Clean(string.Join(",", s.Reasons)));
            b.Append(" from=").Append(positionMs / 1000).Append('s');
            b.Append(" at=").Append(atUtc.ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ"));
            return b.ToString();
        }

        /// <summary>
        /// One line about the sound level of an episode: the player's volume (read back from the player, 0..1), the server's loudness
        /// reading for the file (none when it has not been measured) and the gain it suggested. "when" is "start" or "end"; comparing
        /// the two, and one episode with the next, shows whether anything moves the volume while a chain of episodes plays.
        /// </summary>
        public static string Volume(string when, double playerVolume, Loudness l, string audioCodec)
        {
            var b = new StringBuilder("volume ");
            b.Append(Clean(when)).Append(" player=").Append(playerVolume.ToString("0.000", System.Globalization.CultureInfo.InvariantCulture));
            if (l == null) b.Append(" loudness=none");
            else
                b.Append(" loudness=").Append(l.IntegratedLufs.ToString("0.0", System.Globalization.CultureInfo.InvariantCulture))
                 .Append("LUFS gain=").Append(l.GainDb.ToString("0.0", System.Globalization.CultureInfo.InvariantCulture)).Append("dB");
            b.Append(" audio=").Append(Clean(audioCodec));
            return b.ToString();
        }

        /// <summary>True when a saved note says playback was on (so the app ending without notice is worth a report).</summary>
        public static bool WasPlaying(string note) => note != null && note.StartsWith(Prefix, StringComparison.Ordinal);

        const string OpeningPrefix = "opening ";

        /// <summary>The note while a screen opens: "opening newhot [510/1024 MB] version 1.0.223.0".</summary>
        public static string Opening(string route, string memory, string version) =>
            OpeningPrefix + Clean(route) + (string.IsNullOrEmpty(memory) ? "" : " [" + memory + "]") + " version " + Clean(version);

        public static bool WasOpening(string note) => note != null && note.StartsWith(OpeningPrefix, StringComparison.Ordinal);

        static string Clean(string s)
        {
            s = (s ?? "?").Replace("\r", " ").Replace("\n", " ").Trim();
            return s.Length == 0 ? "?" : s.Length > 60 ? s.Substring(0, 60) : s;
        }
    }
}
