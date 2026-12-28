namespace Tachyon.Core.Playback
{
    /// <summary>
    /// Which "still starting" sentence to show under the spinner, from how long this play attempt has been waiting.
    /// One clock per attempt: the caller starts it when the player begins opening and does not restart it between
    /// opening and buffering. The words are the same on every app.
    /// </summary>
    public static class SlowStartNotice
    {
        public const long FirstAfterMs = 5000;
        public const long SecondAfterMs = 20000;

        public const string FirstText = "Still starting. This can take up to a minute on a slow connection.";
        public const string FirstHeavyText = "This is a 4K HDR file, so it can take longer to start. " + FirstText;
        public const string SecondText = "Still working. Large 4K or HDR files take longer, and a slow connection makes it worse. You can keep waiting or go back.";

        /// <summary>True for a picture of 4K or more, or one with HDR / Dolby Vision (anything but plain SDR).</summary>
        public static bool IsHeavy(int? height, string hdr)
        {
            var h = (hdr ?? "").Trim().ToLowerInvariant();
            return (height ?? 0) >= 2160 || (h.Length > 0 && h != "sdr" && h != "none");
        }

        /// <summary>The sentence for this long a wait, or null while nothing needs saying yet.</summary>
        public static string Message(long waitedMs, bool heavy, bool resumed = false)
        {
            if (resumed) return ResumeAfterRestart.Notice;   // after a server restart the wait is explained from the first second
            if (waitedMs >= SecondAfterMs) return SecondText;
            if (waitedMs >= FirstAfterMs) return heavy ? FirstHeavyText : FirstText;
            return null;
        }
    }
}
