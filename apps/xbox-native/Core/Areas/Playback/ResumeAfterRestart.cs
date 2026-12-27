using System;

namespace Tachyon.Core.Playback
{
    /// <summary>
    /// Picking up where the viewer left off after the server restarted. A restart wipes the playing sessions, so a player
    /// that keeps asking for the old one gets nothing. Pure: the player asks <see cref="Decide"/> and does what it says.
    /// The same numbers and words are in every app (see `session_ended` in docs/api.md).
    /// </summary>
    public static class ResumeAfterRestart
    {
        /// <summary>The server's code for a session that no longer exists (410).</summary>
        public const string SessionEnded = "session_ended";

        /// <summary>Shown while the new session starts, in place of "Still starting".</summary>
        public const string Notice = "Tachyon restarted, picking up where you left off";
        public const string GiveUpText = "Tachyon restarted and couldn't pick up where you left off. Go back and press play again.";

        /// <summary>After a restart warning, this long with nothing coming from the player means the session is gone.</summary>
        public const long SilenceMs = 10000;
        /// <summary>New sessions tried in a row (without a picture in between) before giving up.</summary>
        public const int MaxTries = 4;
        /// <summary>Wait before the n-th new session.</summary>
        public static readonly long[] BackoffMs = { 0, 2000, 5000, 10000 };

        public enum Action { Wait, Restart, GiveUp }

        public struct Decision
        {
            public Action Action;
            public long AtMs;
            public long DelayMs;
        }

        public static bool IsSessionEnded(string code) => code == SessionEnded;

        /// <param name="endedByServer">The server said session_ended (410).</param>
        /// <param name="warned">A restart warning was shown during this play.</param>
        /// <param name="silentMs">How long nothing has come from the player.</param>
        /// <param name="tries">New sessions already tried since the last picture.</param>
        public static Decision Decide(bool endedByServer, bool warned, long silentMs, int tries, long positionMs)
        {
            if (!(endedByServer || (warned && silentMs >= SilenceMs))) return new Decision { Action = Action.Wait };
            if (tries >= MaxTries) return new Decision { Action = Action.GiveUp };
            return new Decision { Action = Action.Restart, AtMs = Math.Max(0, positionMs), DelayMs = BackoffMs[Math.Min(Math.Max(tries, 0), BackoffMs.Length - 1)] };
        }
    }
}
