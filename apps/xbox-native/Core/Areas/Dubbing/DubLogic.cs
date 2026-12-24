// AI dubbing decisions with no UI and no network: whether to offer it, the plain state line, and how the server's dub
// tracks map onto the audio tracks Windows lists for the stream (MediaPlaybackItem.AudioTracks).
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using Tachyon.Core.Playback;

namespace Tachyon.Core
{
    public static class DubLogic
    {
        public const string MixDuck = "duck";
        public const string MixVoice = "voice";
        public const string StateReady = "ready";
        public const string StatePreparing = "preparing";

        /// <summary>
        /// Dubbing shows only when the server says it is on (/ai/status), the list of languages is not empty and this is not a
        /// children's profile the owner keeps it from. Either answer missing (an older server) hides it.
        /// </summary>
        public static bool Offered(AiStatus ai, DubLanguages languages)
        {
            if (ai == null || ai.Features == null || !ai.Features.Dubbing) return false;
            if (languages == null || !languages.Enabled || languages.KidsBlocked) return false;
            return languages.Languages != null && languages.Languages.Count > 0;
        }

        /// <summary>"voice" stays, anything else is "duck" (the original quietly underneath).</summary>
        public static string MixOrDefault(string mix) { return mix == MixVoice ? MixVoice : MixDuck; }

        public static string MixName(string mix) { return MixOrDefault(mix) == MixVoice ? "Voices only" : "Voices over the original"; }

        /// <summary>The language's name from the list the server sent, or the tag itself.</summary>
        public static string LanguageName(IEnumerable<DubLanguage> languages, string code)
        {
            if (string.IsNullOrEmpty(code)) return "";
            var found = languages == null ? null : languages.FirstOrDefault(l => string.Equals(l.Code, code, StringComparison.OrdinalIgnoreCase));
            return found != null && !string.IsNullOrEmpty(found.Name) ? found.Name : code;
        }

        /// <summary>
        /// The one plain line about the dub, or null when there is nothing to say. <paramref name="wasReady"/>: it had been
        /// ready before, so being behind again is "catching up" (after a jump) and not a first start.
        /// </summary>
        public static string StateLine(DubStatus s, bool wasReady)
        {
            if (s == null) return null;
            switch (s.State)
            {
                case StatePreparing:
                    if (wasReady) return "Dub catching up. The original sound plays until it is ready.";
                    if (s.EtaSecs.HasValue && s.EtaSecs.Value >= 1)
                        return "Dub starting, about " + Math.Max(1, (int)Math.Round(s.EtaSecs.Value)).ToString(CultureInfo.InvariantCulture) + " s. The original sound plays meanwhile.";
                    return "Dub starting. The original sound plays meanwhile.";
                case "stopped":
                    return "Monthly AI limit reached. What is already made still plays; the rest is in the original sound.";
                case "failed":
                    return "The dub could not be made right now. The original sound keeps playing.";
                default:
                    return null;
            }
        }

        /// <summary>Which mix a dub track of the stream is: 5000 has the original underneath, 5001 is voices only.</summary>
        public static string MixOf(PlayTrack t)
        {
            if (t == null) return MixDuck;
            if (t.Index == 5001) return MixVoice;
            if (t.Index == 5000) return MixDuck;
            return t.Title != null && t.Title.IndexOf("voice only", StringComparison.OrdinalIgnoreCase) >= 0 ? MixVoice : MixDuck;
        }

        /// <summary>The dub track of a session for a mix, or null when the stream carries none for it.</summary>
        public static PlayTrack TrackFor(IEnumerable<PlayTrack> dubs, string mix)
        {
            if (dubs == null) return null;
            return dubs.FirstOrDefault(t => MixOf(t) == MixOrDefault(mix));
        }

        /// <summary>The language the stream's dub tracks are in (null when it has none).</summary>
        public static string StreamLanguage(IEnumerable<PlayTrack> dubs)
        {
            var t = dubs == null ? null : dubs.FirstOrDefault();
            return t == null ? null : t.Language;
        }

        public static bool SameLanguage(string a, string b) { return !string.IsNullOrEmpty(a) && string.Equals(a, b, StringComparison.OrdinalIgnoreCase); }

        /// <summary>
        /// Where a dub sits among the audio tracks Windows lists for the stream: the one whose label is the track's title (the
        /// playlist's NAME), else by order (Original first, then the dub renditions in the playlist's order, 5000 then 5001).
        /// -1 when the player lists too few tracks to be sure.
        /// </summary>
        public static int PlayerOrdinal(IList<string> playerLabels, IList<PlayTrack> dubs, PlayTrack wanted)
        {
            if (playerLabels == null || dubs == null || wanted == null) return -1;
            for (var i = 0; i < playerLabels.Count; i++)
                if (!string.IsNullOrEmpty(wanted.Title) && string.Equals(playerLabels[i], wanted.Title, StringComparison.OrdinalIgnoreCase)) return i;
            var k = dubs.IndexOf(wanted);
            if (k < 0) return -1;
            return playerLabels.Count == dubs.Count + 1 ? 1 + k : -1;
        }

        /// <summary>The original sound among the player's audio tracks: the one labelled Original, else the first.</summary>
        public static int OriginalOrdinal(IList<string> playerLabels)
        {
            if (playerLabels == null || playerLabels.Count == 0) return -1;
            for (var i = 0; i < playerLabels.Count; i++)
                if (string.Equals(playerLabels[i], "Original", StringComparison.OrdinalIgnoreCase)) return i;
            return 0;
        }

        /// <summary>
        /// The stream offers a dub but none of the player's audio tracks is one: Windows did not list the playlist's alternate
        /// renditions (it may not handle the "Original" entry that has no address). Time for the server's fallback.
        /// </summary>
        public static bool NeedsSeparateOriginal(IList<string> playerLabels, IList<PlayTrack> dubs)
        {
            if (dubs == null || dubs.Count == 0) return false;
            if (playerLabels == null) return true;
            return !dubs.Any(d => PlayerOrdinal(playerLabels, dubs, d) >= 0);
        }

        /// <summary>The master playlist address with the server's fallback on: the original sound listed as a rendition of its own.</summary>
        public static string SeparateOriginalUrl(string url)
        {
            if (string.IsNullOrEmpty(url) || url.IndexOf("originalAudio=", StringComparison.OrdinalIgnoreCase) >= 0) return url;
            return url + (url.IndexOf('?') >= 0 ? "&" : "?") + "originalAudio=separate";
        }
    }
}
