using System.Collections.Generic;
using System.Linq;

namespace Tachyon.Core
{
    /// <summary>A snapshot of what is stored: the server, who is signed in, which profile, and this device's choices.</summary>
    public sealed class AppSettings
    {
        /// <summary>The accent colours (ARGB) a person can pick from; the first is the default.</summary>
        public static readonly long[] Accents = { 0xFFA8B8FF, 0xFF7FE3CC, 0xFFFFC48A, 0xFFFF9CCB };

        public string ServerUrl { get; set; }
        public string Token { get; set; }
        public string ProfileId { get; set; }
        public long Accent { get; set; } = Accents[0];
        public User User { get; set; }
        public List<Profile> Profiles { get; set; } = new List<Profile>();
        /// <summary>Turn loud titles down to a common level.</summary>
        public bool EvenOutVolume { get; set; } = true;
        /// <summary>Keep 5.1 surround as it is. Null = Automatic (what the audio output can do, see SurroundChoice), true = On, false = Off (stereo, voices louder).</summary>
        public bool? KeepSurround { get; set; }
        /// <summary>Keep 5.1 surround as it is (a receiver or soundbar). Off: the server mixes it down to stereo, voices louder.</summary>
        /// <summary>"Are you still watching?" after this many episodes in a row start by themselves (off: never ask).</summary>
        public bool AskStillWatching { get; set; } = true;
        public int StillWatchingEpisodes { get; set; } = 3;
        /// <summary>"Who's watching?" each time the app starts.</summary>
        public bool AskProfileOnLaunch { get; set; } = true;

        public bool SignedIn => !string.IsNullOrWhiteSpace(ServerUrl) && !string.IsNullOrWhiteSpace(Token);

        /// <summary>The chosen profile, else the first one.</summary>
        public Profile Profile => Profiles.FirstOrDefault(p => p.Id == ProfileId) ?? Profiles.FirstOrDefault();

        public Conn ToConn() => new Conn(ServerUrl ?? "", Token, ProfileId ?? Profiles.FirstOrDefault()?.Id);
    }
}
