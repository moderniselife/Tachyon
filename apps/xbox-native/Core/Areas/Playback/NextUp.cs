// Remembers the episode the server suggests after the one that plays, so it is still known once the item has ended
// (the play session is closed and dropped at the end, but "Up next" and the Next button must still reach the next episode).
using Tachyon.Core.Playback;

namespace Tachyon.Core.Playback
{
    public sealed class NextUp
    {
        /// <summary>The server's suggested next episode for the item that is playing or just ended; null when there is none.</summary>
        public PlayItem Item { get; private set; }

        /// <summary>A new play session started: take its suggestion (or none).</summary>
        public void Capture(PlaySession session) { Item = session == null ? null : session.Next; }

        /// <summary>Playback was replaced, stopped or failed: nothing comes next from here. NOT called when an item merely ends.</summary>
        public void Clear() { Item = null; }

        /// <summary>Whether something plays next: the queue's next entry, else the suggested episode.</summary>
        public bool Has(string queueId) => queueId != null || Item != null;
    }
}
