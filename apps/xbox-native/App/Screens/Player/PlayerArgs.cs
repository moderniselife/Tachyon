using Tachyon.Core;
using Tachyon.Core.Playback;

namespace Tachyon.XboxNative.Player
{
    /// <summary>
    /// What to play: the navigation parameter of the "player" route (<c>ShellPage.Current.Go(RouteTable.Player, new PlayerArgs { TitleId = id })</c>).
    /// A plain title id (a string) works too, and so does a Title page's <see cref="TitlePlayRequest"/> (see <see cref="From"/> and <see cref="ToRequest"/>:
    /// the two describe the same thing, field for field).
    /// </summary>
    public sealed class PlayerArgs
    {
        /// <summary>The movie or episode to play. Not needed with a Queue (its first entry plays) or a PartyCode.</summary>
        public string TitleId { get; set; }
        /// <summary>Where to start, in ms. Null: where the server says this profile left off.</summary>
        public long? StartMs { get; set; }
        /// <summary>Play this copy (file) instead of the best one.</summary>
        public string FileId { get; set; }
        public int? AudioIndex { get; set; }
        public int? SubtitleIndex { get; set; }
        /// <summary>A playlist, collection or show to play through (exactly one source), instead of one title.</summary>
        public QueueRequest Queue { get; set; }
        /// <summary>Tune in to this live channel instead (Live TV): no scrub bar, no resume, and leaving gives the tuner back.</summary>
        public string ChannelId { get; set; }
        /// <summary>Join this watch party (its title and place) and stay in step with it.</summary>
        public string PartyCode { get; set; }
        /// <summary>Play this finished download from the device (the Downloads screen): no server session, so it works with no network.</summary>
        public string OfflineJobId { get; set; }
        /// <summary>Play this YouTube video (its key; also a title's trailer) instead: it reports its place and gives the stream back on leaving.</summary>
        public string YouTubeId { get; set; }
        /// <summary>Play this audiobook (the book's id) instead: its parts in order, from where this profile left off (or StartMs), saving its place.</summary>
        public string BookId { get; set; }

        /// <summary>A YouTube video or trailer.</summary>
        public static PlayerArgs ForYouTube(string videoId) { return new PlayerArgs { YouTubeId = videoId }; }

        /// <summary>An audiobook.</summary>
        public static PlayerArgs ForBook(string bookId) { return new PlayerArgs { BookId = bookId }; }

        /// <summary>The player's arguments for what a title page asked for: version, audio, subtitles, start and queue carry over.</summary>
        public static PlayerArgs From(TitlePlayRequest r)
        {
            if (r == null) return new PlayerArgs();
            return new PlayerArgs
            {
                TitleId = r.TitleId,
                FileId = r.FileId,
                AudioIndex = r.AudioIndex,
                SubtitleIndex = r.SubtitleIndex,
                StartMs = r.StartMs,
                Queue = r.Queue
            };
        }

        /// <summary>The same thing as a title page's request (a watch party has no equivalent there and is left out).</summary>
        public TitlePlayRequest ToRequest()
        {
            return new TitlePlayRequest
            {
                TitleId = TitleId,
                FileId = FileId,
                AudioIndex = AudioIndex,
                SubtitleIndex = SubtitleIndex,
                StartMs = StartMs,
                Queue = Queue
            };
        }

        /// <summary>What a route parameter means: PlayerArgs, a TitlePlayRequest or a plain title id.</summary>
        public static PlayerArgs FromRouteParameter(object parameter)
        {
            var a = parameter as PlayerArgs;
            if (a != null) return a;
            var r = parameter as TitlePlayRequest;
            if (r != null) return From(r);
            return new PlayerArgs { TitleId = parameter as string };
        }
    }
}
