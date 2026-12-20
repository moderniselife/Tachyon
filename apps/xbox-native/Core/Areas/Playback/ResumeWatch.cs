namespace Tachyon.Core.Playback
{
    public enum ResumeAction { Wait, Nudge, Reopen }

    /// <summary>
    /// What to do when someone pressed play after a pause and nothing starts. After a long pause the player's
    /// connections to the server can be dead without it knowing (Wi-Fi sleeps, a router forgets an idle connection),
    /// and it can wait for them for half a minute; pausing and playing again used to be the cure. So: five seconds
    /// without moving, ask the player to load again from here; twelve, open the stream again (a new session).
    /// </summary>
    public static class ResumeWatch
    {
        public const double NudgeAfterSeconds = 5;
        public const double ReopenAfterSeconds = 12;

        /// <param name="elapsed">Seconds since play was pressed.</param>
        /// <param name="moved">The picture has moved on from where it was.</param>
        /// <param name="nudged">The player was already asked to load again.</param>
        public static ResumeAction Next(double elapsed, bool moved, bool nudged)
        {
            if (moved) return ResumeAction.Wait;
            if (elapsed >= ReopenAfterSeconds) return ResumeAction.Reopen;
            if (elapsed >= NudgeAfterSeconds && !nudged) return ResumeAction.Nudge;
            return ResumeAction.Wait;
        }
    }
}
