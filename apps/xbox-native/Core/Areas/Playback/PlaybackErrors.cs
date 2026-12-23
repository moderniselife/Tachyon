using System;

namespace Tachyon.Core.Playback
{
    /// <summary>
    /// The playback errors the server names (docs/api.md, "Playback errors") and the plain words every app says for them.
    /// The default texts must equal the server's, so a person reads the same sentence on every app.
    /// </summary>
    public static class PlaybackErrors
    {
        public const string StreamStopped = "stream_stopped";
        public const string ChannelUnavailable = "channel_unavailable";
        public const string TitleMissing = "title_missing";

        public const string ChannelUnavailableText = "This channel isn't available right now";
        public const string TitleMissingText = "This title isn't in the library any more";
        public const string StreamStoppedText = "This stream was stopped by the server";

        /// <summary>Shown under the spinner when opening or buffering takes longer than <see cref="SlowAfterMs"/>.</summary>
        public const string SlowSourceText = "The source is slow, still trying…";

        public const long SlowAfterMs = 10000;

        /// <summary>The slow-source notice shows once the player has been opening or buffering for 10 s.</summary>
        public static bool ShowSlowNotice(long waitingMs) => waitingMs >= SlowAfterMs;

        public static bool IsStopped(string code) => code == StreamStopped;

        /// <summary>
        /// Trying again cannot help when the server ended the stream on purpose or the title is gone; for a channel
        /// that is down or a slow source it can (the server checks it again later).
        /// </summary>
        public static bool CanRetry(string code) => code != StreamStopped && code != TitleMissing;

        /// <summary>The words for a server answer: the server's own message, else the default for its code.</summary>
        public static string Message(string code, string serverMessage)
        {
            if (code == StreamStopped) return string.IsNullOrWhiteSpace(serverMessage) ? StreamStoppedText : serverMessage.Trim();
            if (!string.IsNullOrWhiteSpace(serverMessage)) return serverMessage;
            switch (code)
            {
                case ChannelUnavailable: return ChannelUnavailableText;
                case TitleMissing: return TitleMissingText;
            }
            return null;
        }

        /// <summary>The big line over the message on the player's error screen.</summary>
        public static string Heading(string code)
        {
            switch (code)
            {
                case StreamStopped: return "Stream stopped";
                case ChannelUnavailable: return "Channel unavailable";
                case TitleMissing: return "Not in the library";
            }
            return "Can't play this";
        }

        public static string Message(PlaybackApiException e) => e == null ? null : Message(e.Code, e.Message) ?? e.Message;
    }
}
