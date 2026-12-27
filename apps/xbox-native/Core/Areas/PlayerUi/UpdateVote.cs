// The server update vote in the player's "restart coming" banner: what /server/notice sends and the
// words, in the viewer's own time zone. Same wording as the web, Android and Apple apps.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Tachyon.Core.PlayerUi
{
    /// <summary>One answer to "when should it go in?". <see cref="At"/> is when it would install if decided now (unix seconds).</summary>
    public sealed class UpdateChoice
    {
        public string Id { get; set; }
        public string Label { get; set; }
        public long At { get; set; }
        public int Votes { get; set; }
    }

    /// <summary>An update that waits for a decision (<c>voting</c>), has one (<c>decided</c>) or goes in soon (<c>urgent</c>).</summary>
    public sealed class UpdateNotice
    {
        public string State { get; set; }
        public long ClosesAt { get; set; }
        public long? InstallAt { get; set; }
        public List<string> Summary { get; set; }
        public List<UpdateChoice> Choices { get; set; }
        public string Decided { get; set; }
    }

    /// <summary><c>GET /update/poll</c> and <c>POST /update/vote</c>.</summary>
    public sealed class UpdatePollAnswer
    {
        public UpdateNotice Update { get; set; }
        public string MyVote { get; set; }
    }

    /// <summary><c>GET /server/notice</c>: the restart about to happen and the update vote. An older server sends no <c>update</c>.</summary>
    public sealed class ServerNoticeAnswer
    {
        public long? RestartAt { get; set; }
        public UpdateNotice Update { get; set; }
    }

    public static class UpdateVoteLogic
    {
        /// <summary>A clock time in the viewer's own zone: "3:00 AM".</summary>
        public static string Clock(long atSecs, TimeZoneInfo zone = null, CultureInfo culture = null)
        {
            var utc = DateTimeOffset.FromUnixTimeSeconds(atSecs);
            var local = TimeZoneInfo.ConvertTime(utc, zone ?? TimeZoneInfo.Local);
            return local.ToString("t", culture ?? CultureInfo.CurrentCulture).Replace(' ', ' ');
        }

        /// <summary>What a choice says; tonight and tomorrow carry the viewer's own clock time (the server's 3 am is in the admin's zone).</summary>
        public static string ChoiceText(UpdateChoice c, TimeZoneInfo zone = null, CultureInfo culture = null)
        {
            if (c.Id == "night") return "Tonight · " + Clock(c.At, zone, culture);
            if (c.Id == "tomorrow") return "Tomorrow · " + Clock(c.At, zone, culture);
            return c.Label ?? "";
        }

        /// <summary>The button text: the choice, the number of votes when there are any, and a tick on the one picked.</summary>
        public static string ButtonText(UpdateChoice c, bool picked, TimeZoneInfo zone = null, CultureInfo culture = null) =>
            (picked ? "✓ " : "") + ChoiceText(c, zone, culture) + (c.Votes > 0 ? " · " + c.Votes.ToString(CultureInfo.InvariantCulture) : "");

        /// <summary>The line above the choices, or instead of them once decided (or urgent).</summary>
        public static string Line(UpdateNotice u, long nowSecs, TimeZoneInfo zone = null, CultureInfo culture = null)
        {
            if (u.State == "urgent")
            {
                var left = Math.Max(0, (u.InstallAt ?? nowSecs) - nowSecs);
                if (left <= 0) return "An urgent fix is going in. You'll carry on right where you are.";
                var when = left < 90 ? left.ToString(CultureInfo.InvariantCulture) + " s" : ((long)Math.Round(left / 60.0, MidpointRounding.AwayFromZero)).ToString(CultureInfo.InvariantCulture) + " minutes";
                return "An urgent fix is going in, in " + when + ". You'll carry on right where you are.";
            }
            if (u.State == "decided" && u.InstallAt.HasValue)
                return "The update goes in at " + Clock(u.InstallAt.Value, zone, culture) + ", or earlier if nobody is watching. You'll get a 30 second warning.";
            var mins = Math.Max(0, (long)Math.Ceiling((u.ClosesAt - nowSecs) / 60.0));
            return "A server update is waiting. When should it go in? Voting closes in " + mins.ToString(CultureInfo.InvariantCulture) + " min.";
        }

        /// <summary>Whether there is anything to vote on right now.</summary>
        public static bool CanVote(UpdateNotice u, long nowSecs) =>
            u != null && u.State == "voting" && nowSecs < u.ClosesAt && u.Choices != null && u.Choices.Count > 0;

        /// <summary>The choice to show as picked: our own vote while it is still one of the choices, else the decided one.</summary>
        public static string Selected(UpdateNotice u, string myVote)
        {
            if (myVote != null && u.Choices != null && u.Choices.Any(c => c.Id == myVote)) return myVote;
            return u.Decided;
        }
    }
}
