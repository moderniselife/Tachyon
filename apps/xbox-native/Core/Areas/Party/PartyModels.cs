// Watch together: one movie or episode (or a Live TV channel) played in step for everyone in the party.
// Ported from apps/android .../data/Party.kt and apps/apple .../Party.swift.
using System;
using System.Collections.Generic;
using System.Linq;

namespace Tachyon.Core.Parties
{
    public class PartyMember
    {
        public string Name { get; set; } = "";
        public bool Host { get; set; }
        public bool You { get; set; }
        public long? PositionMs { get; set; }
        public bool Buffering { get; set; }
    }

    public class Party
    {
        public string Code { get; set; } = "";
        /// <summary>"live": a Live TV party (everyone on the same channel; changing channel moves everyone).</summary>
        public string Kind { get; set; } = "title";
        /// <summary>Empty for a Live TV party.</summary>
        public string TitleId { get; set; } = "";
        /// <summary>A Live TV party's channel.</summary>
        public string ChannelId { get; set; }
        public string Title { get; set; } = "";
        public string ShowTitle { get; set; }
        public bool Playing { get; set; }
        public long PositionMs { get; set; }
        /// <summary>Where the picture is now, worked out by the server when it answered.</summary>
        public long PositionNowMs { get; set; }
        /// <summary>Goes up each time someone plays, pauses, seeks or moves to another title.</summary>
        public long Version { get; set; }
        public string ChangedBy { get; set; }
        public bool Host { get; set; }
        public List<PartyMember> Members { get; set; } = new List<PartyMember>();

        public bool IsLive => Kind == "live";
        /// <summary>"Show: Episode", or the film's name.</summary>
        public string DisplayTitle => string.IsNullOrEmpty(ShowTitle) ? Title : ShowTitle + ": " + Title;
    }

    /// <summary>What a player in a party should do after hearing from it (the same rules as the web player).</summary>
    public struct PartyStep : IEquatable<PartyStep>
    {
        /// <summary>Open this title (the party moved on).</summary>
        public string Open { get; }
        /// <summary>This player moved on first: tell the party.</summary>
        public bool Announce { get; }
        public long? SeekMs { get; }
        /// <summary>true: play, false: pause, null: leave as is.</summary>
        public bool? Play { get; }

        public PartyStep(string open = null, bool announce = false, long? seekMs = null, bool? play = null)
        {
            Open = open; Announce = announce; SeekMs = seekMs; Play = play;
        }

        public bool IsEmpty => Open == null && !Announce && SeekMs == null && Play == null;
        public bool Equals(PartyStep o) => Open == o.Open && Announce == o.Announce && SeekMs == o.SeekMs && Play == o.Play;
        public override bool Equals(object obj) => obj is PartyStep && Equals((PartyStep)obj);
        public override int GetHashCode() => ((Open ?? "").GetHashCode() * 31 + Announce.GetHashCode()) * 31 + (SeekMs ?? -1).GetHashCode() * 7 + (Play.HasValue ? (Play.Value ? 1 : 2) : 0);
        public override string ToString() => "PartyStep(open=" + Open + ", announce=" + Announce + ", seek=" + SeekMs + ", play=" + Play + ")";
    }

    public static class PartySync
    {
        public const long JumpAfterCommandMs = 1000;
        public const long JumpWhileDriftingMs = 3000;

        /// <param name="lastVersion">The version this player last acted on (null: just joined).</param>
        /// <param name="partyTitleBefore">The title the party was on when this player last heard from it.</param>
        /// <param name="halfTripMs">Half the beat's round trip.</param>
        public static PartyStep Step(Party p, string titleId, long positionMs, bool paused, long? lastVersion, string partyTitleBefore, long halfTripMs = 0)
        {
            if (p.TitleId != titleId)
            {
                if (partyTitleBefore == p.TitleId && lastVersion == p.Version) return new PartyStep(announce: true);
                return new PartyStep(open: p.TitleId);
            }
            var target = p.PositionNowMs + (p.Playing ? halfTripMs : 0);
            var drift = Math.Abs(positionMs - target);
            var fresh = lastVersion == null || p.Version != lastVersion;
            var jump = fresh ? drift > JumpAfterCommandMs : p.Playing && drift > JumpWhileDriftingMs;
            bool? play = paused == p.Playing ? p.Playing : (bool?)null;
            return new PartyStep(seekMs: jump ? target : (long?)null, play: play);
        }

        /// <summary>The code as typed or read out: letters and digits, upper case.</summary>
        public static string Normalise(string code) => new string((code ?? "").Where(char.IsLetterOrDigit).ToArray()).ToUpperInvariant();
    }
}
