using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    public class ResumeWatchTests
    {
        [Fact]
        public void A_player_that_moves_is_left_alone() => Assert.Equal(ResumeAction.Wait, ResumeWatch.Next(30, true, false));

        [Fact]
        public void Five_seconds_without_moving_nudges_once()
        {
            Assert.Equal(ResumeAction.Wait, ResumeWatch.Next(4, false, false));
            Assert.Equal(ResumeAction.Nudge, ResumeWatch.Next(5, false, false));
            Assert.Equal(ResumeAction.Wait, ResumeWatch.Next(6, false, true));
        }

        [Fact]
        public void Twelve_seconds_without_moving_opens_the_stream_again()
        {
            Assert.Equal(ResumeAction.Reopen, ResumeWatch.Next(12, false, true));
            Assert.Equal(ResumeAction.Reopen, ResumeWatch.Next(12, false, false));
        }

        [Fact]
        public void The_first_load_is_not_a_stall()
        {
            Assert.False(ResumeWatch.Arms(false, 600_000));
            Assert.False(ResumeWatch.Arms(true, 0));
            Assert.True(ResumeWatch.Arms(true, 600_000));
        }
    }
}
