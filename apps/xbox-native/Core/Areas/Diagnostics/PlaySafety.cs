using System;

namespace Tachyon.Core.Diagnostics
{
    /// <summary>
    /// How carefully the player plays. It starts at Normal. Each time the console ends the app soon after Play was pressed, the next
    /// start goes one step down, leaving out more of what could be the cause; a new version of the app starts at Normal again.
    /// The step is in every trail, so the first one that plays also says what the cause was.
    /// </summary>
    public static class PlaySafety
    {
        public const int Normal = 0;
        /// <summary>No frosted glass over the video, the console's own media controls are left alone, and the display is not asked (1080p, no HDR).</summary>
        public const int PlainScreen = 1;
        /// <summary>That, and the server is asked for plain 1080p H.264 without HDR, so far less memory is needed.</summary>
        public const int LightVideo = 2;

        /// <summary>The step to use after a run that ended without notice (its trail), or the same one when that run had been playing for a while.</summary>
        public static int After(int step, string trail)
        {
            step = Clamp(step);
            return PlayBreadcrumb.WasPlaying(trail) && !PlayTrail.PlayedWell(trail) ? Clamp(step + 1) : step;
        }

        public static int Clamp(int step) => Math.Max(Normal, Math.Min(LightVideo, step));

        public static string Name(int step) => step >= LightVideo ? "2 (plain screen, 1080p H.264)" : step == PlainScreen ? "1 (plain screen)" : "0 (normal)";

        /// <summary>What to ask the server for at this step.</summary>
        public static Playback.DeviceProfile Profile(Playback.DeviceProfile p, int step)
        {
            if (step < LightVideo || p == null) return p;
            return new Playback.DeviceProfile
            {
                Containers = new System.Collections.Generic.List<string> { "mp4" },
                VideoCodecs = new System.Collections.Generic.List<string> { "h264" },
                AudioCodecs = new System.Collections.Generic.List<string> { "aac" },
                MaxHeight = Math.Min(1080, p.MaxHeight),
                Hdr = false,
                Subtitles = p.Subtitles,
                Hls = true,
                HardwareH264Only = p.HardwareH264Only,
                MaxAudioChannels = p.MaxAudioChannels,
            };
        }
    }
}
