using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    public class ResumeAfterRestartTests
    {
        [Fact]
        public void WaitsWhileNothingIsWrong()
        {
            Assert.Equal(ResumeAfterRestart.Action.Wait, ResumeAfterRestart.Decide(false, false, 0, 0, 754000).Action);
            Assert.Equal(ResumeAfterRestart.Action.Wait, ResumeAfterRestart.Decide(false, false, 60000, 0, 754000).Action); // slow, but no restart warning
            Assert.Equal(ResumeAfterRestart.Action.Wait, ResumeAfterRestart.Decide(false, true, 9999, 0, 754000).Action);
        }

        [Fact]
        public void NewSessionAtThePositionWhenTheServerSaysItEnded()
        {
            var d = ResumeAfterRestart.Decide(true, false, 0, 0, 754322);
            Assert.Equal(ResumeAfterRestart.Action.Restart, d.Action);
            Assert.Equal(754322, d.AtMs);
            Assert.Equal(0, d.DelayMs);
        }

        [Fact]
        public void NewSessionAfterTenSecondsOfSilenceOnceARestartWasAnnounced()
        {
            var d = ResumeAfterRestart.Decide(false, true, 10000, 0, 754322);
            Assert.Equal(ResumeAfterRestart.Action.Restart, d.Action);
            Assert.Equal(754322, d.AtMs);
        }

        [Fact]
        public void BacksOffThenGivesUp()
        {
            Assert.Equal(0, ResumeAfterRestart.Decide(true, false, 0, 0, 1000).DelayMs);
            Assert.Equal(2000, ResumeAfterRestart.Decide(true, false, 0, 1, 1000).DelayMs);
            Assert.Equal(5000, ResumeAfterRestart.Decide(true, false, 0, 2, 1000).DelayMs);
            Assert.Equal(10000, ResumeAfterRestart.Decide(true, false, 0, 3, 1000).DelayMs);
            Assert.Equal(ResumeAfterRestart.Action.GiveUp, ResumeAfterRestart.Decide(true, false, 0, ResumeAfterRestart.MaxTries, 1000).Action);
        }

        [Fact]
        public void NeverStartsBeforeTheBeginning()
        {
            Assert.Equal(0, ResumeAfterRestart.Decide(true, false, 0, 0, -5).AtMs);
        }

        [Fact]
        public void TheRestartNoticeReplacesStillStartingFromTheFirstSecond()
        {
            Assert.Equal("Tachyon restarted, picking up where you left off", SlowStartNotice.Message(0, false, true));
            Assert.Equal("Tachyon restarted, picking up where you left off", SlowStartNotice.Message(30000, true, true));
            Assert.Null(SlowStartNotice.Message(1000, false));
        }

        [Fact]
        public void TheSessionEndedAnswerIsRecognised()
        {
            var e = PlaybackApiException.From(410, "Gone", "{\"error\":{\"code\":\"session_ended\",\"message\":\"x\"}}");
            Assert.True(ResumeAfterRestart.IsSessionEnded(e.Code));
            Assert.False(ResumeAfterRestart.IsSessionEnded(PlaybackApiException.From(410, "Gone", "{\"error\":{\"code\":\"stream_stopped\",\"message\":\"x\"}}").Code));
        }
    }
}
