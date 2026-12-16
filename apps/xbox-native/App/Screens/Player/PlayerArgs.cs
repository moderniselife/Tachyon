using Tachyon.Core.Playback;

namespace Tachyon.XboxNative.Player
{
    /// <summary>
    /// What to play: the navigation parameter of the "player" route (<c>ShellPage.Current.Go(RouteTable.Player, new PlayerArgs { TitleId = id })</c>).
    /// A plain title id (a string) works too. When Core/Areas/Title/PlayRequest.cs lands, give it a method that builds one of these
    /// (or copy its fields): the two are meant to describe the same thing.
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
    }
}
