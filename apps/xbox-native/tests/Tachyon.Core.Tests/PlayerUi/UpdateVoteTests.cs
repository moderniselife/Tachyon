using System;
using System.Collections.Generic;
using System.Globalization;
using Newtonsoft.Json;
using Tachyon.Core.PlayerUi;
using Xunit;

namespace Tachyon.Core.Tests.PlayerUi
{
    // 1_800_000_000 = 2027-01-15 08:00:00 UTC = 19:00 in Sydney (UTC+11 in January)
    public class UpdateVoteTests
    {
        const long T0 = 1_800_000_000;
        static readonly TimeZoneInfo Utc = TimeZoneInfo.Utc;
        static readonly TimeZoneInfo Sydney = TimeZoneInfo.CreateCustomTimeZone("sydney", TimeSpan.FromHours(11), "sydney", "sydney");
        static readonly CultureInfo Us = new CultureInfo("en-US");

        static List<UpdateChoice> Choices() => new List<UpdateChoice>
        {
            new UpdateChoice { Id = "now", Label = "Now", At = T0, Votes = 0 },
            new UpdateChoice { Id = "1h", Label = "In 1 hour", At = T0 + 3600, Votes = 1 },
            new UpdateChoice { Id = "night", Label = "Tonight at 3 am", At = T0 + 7 * 3600, Votes = 2 },
            new UpdateChoice { Id = "tomorrow", Label = "Tomorrow", At = T0 + 24 * 3600, Votes = 0 },
        };
        static UpdateNotice Voting() => new UpdateNotice { State = "voting", ClosesAt = T0 + 3000, Summary = new List<string>(), Choices = Choices() };

        [Fact]
        public void ClockIsInTheViewersZone()
        {
            Assert.Equal("8:00 AM", UpdateVoteLogic.Clock(T0, Utc, Us));
            Assert.Equal("7:00 PM", UpdateVoteLogic.Clock(T0, Sydney, Us));
        }

        [Fact]
        public void NightAndTomorrowCarryLocalTime()
        {
            var c = Choices();
            Assert.Equal("Now", UpdateVoteLogic.ChoiceText(c[0], Utc, Us));
            Assert.Equal("Tonight · 3:00 PM", UpdateVoteLogic.ChoiceText(c[2], Utc, Us));
            Assert.Equal("Tonight · 2:00 AM · 2", UpdateVoteLogic.ButtonText(c[2], false, Sydney, Us));
            Assert.Equal("✓ In 1 hour · 1", UpdateVoteLogic.ButtonText(c[1], true, Utc, Us));
            Assert.Equal("Tomorrow · 7:00 PM", UpdateVoteLogic.ChoiceText(c[3], Sydney, Us));
        }

        [Fact]
        public void LinesCountDownAndNameTheDecidedTime()
        {
            Assert.EndsWith("Voting closes in 50 min.", UpdateVoteLogic.Line(Voting(), T0, Utc, Us));
            Assert.EndsWith("Voting closes in 1 min.", UpdateVoteLogic.Line(Voting(), T0 + 2990, Utc, Us));
            var decided = Voting(); decided.State = "decided"; decided.InstallAt = T0 + 3600; decided.Decided = "1h";
            Assert.Equal("The update goes in at 9:00 AM, or earlier if nobody is watching. You'll get a 30 second warning.", UpdateVoteLogic.Line(decided, T0, Utc, Us));
            Assert.StartsWith("The update goes in at 8:00 PM", UpdateVoteLogic.Line(decided, T0, Sydney, Us));
        }

        [Fact]
        public void UrgentHasNoVote()
        {
            var u = Voting(); u.State = "urgent"; u.InstallAt = T0 + 300;
            Assert.StartsWith("An urgent fix is going in, in 5 minutes.", UpdateVoteLogic.Line(u, T0));
            Assert.StartsWith("An urgent fix is going in, in 30 s.", UpdateVoteLogic.Line(u, T0 + 270));
            Assert.StartsWith("An urgent fix is going in.", UpdateVoteLogic.Line(u, T0 + 400));
            Assert.False(UpdateVoteLogic.CanVote(u, T0));
        }

        [Fact]
        public void VotingIsOnlyOpenWhileItLasts()
        {
            Assert.True(UpdateVoteLogic.CanVote(Voting(), T0));
            Assert.False(UpdateVoteLogic.CanVote(Voting(), T0 + 3001));
            Assert.False(UpdateVoteLogic.CanVote(null, T0));
        }

        [Fact]
        public void SelectedIsOurVoteOtherwiseTheDecidedOne()
        {
            Assert.Equal("1h", UpdateVoteLogic.Selected(Voting(), "1h"));
            Assert.Null(UpdateVoteLogic.Selected(Voting(), "gone"));
            var d = Voting(); d.Decided = "night";
            Assert.Equal("night", UpdateVoteLogic.Selected(d, null));
        }

        [Fact]
        public void OlderServersSendNoUpdate()
        {
            Assert.Null(JsonConvert.DeserializeObject<ServerNoticeAnswer>("{\"restartAt\":null}").Update);
            var n = JsonConvert.DeserializeObject<ServerNoticeAnswer>("{\"restartAt\":null,\"update\":{\"state\":\"voting\",\"closesAt\":5,\"installAt\":null,\"summary\":[\"a\"],\"choices\":[{\"id\":\"now\",\"label\":\"Now\",\"at\":7,\"votes\":2}],\"decided\":null}}");
            Assert.Equal(2, n.Update.Choices[0].Votes);
            Assert.Equal(7, n.Update.Choices[0].At);
        }
    }
}
