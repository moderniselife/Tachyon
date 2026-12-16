using Tachyon.Core.Parties;
using Xunit;

namespace Tachyon.Core.Tests.Party
{
    // Ported from apps/android PartySyncTest.kt
    public class PartySyncTests
    {
        static Tachyon.Core.Parties.Party P(string titleId = "t1", bool playing = true, long positionNow = 60_000, long version = 4) => new Tachyon.Core.Parties.Party
        {
            Code = "K7MQ2X", TitleId = titleId, Title = "Arrival", Playing = playing, PositionMs = 60_000, PositionNowMs = positionNow, Version = version,
        };

        [Fact]
        public void JoinsAtThePartysPlace() =>
            Assert.Equal(new PartyStep(seekMs: 60_100, play: true), PartySync.Step(P(), "t1", 0, true, null, null, 100));

        [Fact]
        public void InStepIsLeftAlone() =>
            Assert.Equal(new PartyStep(), PartySync.Step(P(), "t1", 61_500, false, 4, "t1"));

        [Fact]
        public void DriftIsCaughtUp() =>
            Assert.Equal(new PartyStep(seekMs: 60_000), PartySync.Step(P(), "t1", 52_000, false, 4, "t1"));

        [Fact]
        public void FollowsSomeoneElsesPause() =>
            Assert.Equal(new PartyStep(seekMs: 90_000, play: false), PartySync.Step(P(playing: false, positionNow: 90_000, version: 5), "t1", 61_000, false, 4, "t1"));

        [Fact]
        public void OpensTheNextEpisodeThePartyMovedTo() =>
            Assert.Equal(new PartyStep(open: "t2"), PartySync.Step(P(titleId: "t2", version: 5), "t1", 0, false, 4, "t1"));

        [Fact]
        public void AnnouncesWhenThisPlayerMovedOnFirst() =>
            Assert.Equal(new PartyStep(announce: true), PartySync.Step(P(), "t2", 0, false, 4, "t1"));

        [Fact]
        public void CodesAreNormalised() => Assert.Equal("ABC23X", PartySync.Normalise("abc-23x"));

        [Fact]
        public void APausedPartyDoesNotChaseDriftBetweenCommands() =>
            Assert.Equal(new PartyStep(), PartySync.Step(P(playing: false, positionNow: 60_000), "t1", 10_000, true, 4, "t1"));

        [Fact]
        public void HalfTheRoundTripIsClampedAndNeverNegative()
        {
            Assert.Equal(100, PartyClock.HalfTripMs(1_000, 1_200));
            Assert.Equal(0, PartyClock.HalfTripMs(1_000, 900));
            Assert.Equal(2_000, PartyClock.HalfTripMs(0, 60_000));
        }
    }
}
