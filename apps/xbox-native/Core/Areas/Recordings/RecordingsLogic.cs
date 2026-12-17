using System.Linq;

namespace Tachyon.Core
{
    /// <summary>Words for the Recordings screen (RecordingsTab in Android's LiveScreens.kt).</summary>
    public static class RecordingsLogic
    {
        public const string Empty = "No recordings. Pick a programme in the guide and choose Record or Record series.";

        /// <summary>A finished recording that became a library title can be played.</summary>
        public static bool CanPlay(Recording r) => r != null && r.State == "recorded" && !string.IsNullOrEmpty(r.TitleId);

        /// <summary>"Delete" for a finished recording, "Cancel" for one still to come.</summary>
        public static string ActionLabel(Recording r) => r != null && r.State == "recorded" ? "Delete" : "Cancel";

        /// <summary>"Delete \"News\"?" or "Cancel \"News\"?".</summary>
        public static string ConfirmTitle(Recording r) => ActionLabel(r) + " \"" + (r?.Title ?? "") + "\"?";

        public static string ConfirmMessage(Recording r) => r != null && r.State == "recorded"
            ? "The recording is removed from the server. You can't get it back."
            : r != null && r.State == "recording"
                ? "It stops recording now. What was recorded so far is kept or removed by the server."
                : "It won't be recorded.";

        /// <summary>"Title  S1E2".</summary>
        public static string TitleLine(Recording r) =>
            string.Join("  ", new[] { r.Title, r.EpisodeNum }.Where(s => !string.IsNullOrWhiteSpace(s)));

        /// <summary>"Seven" or "Seven  ·  Thu 17 Dec, 9:00 PM" when the time is given (already formatted).</summary>
        public static string WhenLine(Recording r, string when) =>
            string.IsNullOrEmpty(when) ? r.ChannelName : r.ChannelName + "  ·  " + when;

        /// <summary>"Recorded  ·  tap to play", "Failed - disk full".</summary>
        public static string StateLine(Recording r)
        {
            var s = string.IsNullOrEmpty(r.State) ? "Scheduled" : char.ToUpperInvariant(r.State[0]) + r.State.Substring(1);
            if (!string.IsNullOrWhiteSpace(r.Detail)) s += " - " + r.Detail;
            if (CanPlay(r)) s += "  ·  select to play";
            return s;
        }

        /// <summary>The colour family of a state: recording and failed stand out, recorded is the accent.</summary>
        public static string Tone(Recording r)
        {
            switch (r?.State)
            {
                case "recording": return "live";
                case "conflict":
                case "failed": return "warn";
                case "recorded": return "accent";
                default: return "muted";
            }
        }

        public static string RuleLine(RecordingRule r) =>
            (r.Title ?? r.Keyword ?? "Rule") + (r.NewOnly ? "  (new only)" : "");
    }
}
