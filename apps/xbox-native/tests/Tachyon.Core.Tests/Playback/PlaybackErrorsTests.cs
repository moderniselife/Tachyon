using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    // The wording is the server's (docs/api.md, "Playback errors"): the same sentence on every app.
    public class PlaybackErrorsTests
    {
        static PlaybackApiException Answer(int status, string body) => PlaybackApiException.From(status, "Gone", body);

        [Fact]
        public void AStoppedStreamShowsTheAdminsMessage()
        {
            var e = Answer(410, "{\"error\":{\"code\":\"stream_stopped\",\"message\":\"Server maintenance, back in 10 minutes\"}}");
            Assert.True(PlaybackErrors.IsStopped(e.Code));
            Assert.Equal("Server maintenance, back in 10 minutes", PlaybackErrors.Message(e));
        }

        [Fact]
        public void ABlankStopMessageGetsTheDefaultSentence()
        {
            var e = Answer(410, "{\"error\":{\"code\":\"stream_stopped\",\"message\":\"  \"}}");
            Assert.Equal("This stream was stopped by the server", PlaybackErrors.Message(e));
            Assert.Equal("This stream was stopped by the server", PlaybackErrors.Message("stream_stopped", null));
        }

        [Fact]
        public void TheDefaultSentencesMatchTheServers()
        {
            Assert.Equal("This channel isn't available right now", PlaybackErrors.Message("channel_unavailable", null));
            Assert.Equal("This title isn't in the library any more", PlaybackErrors.Message("title_missing", null));
            Assert.Equal("The source is slow, still trying…", PlaybackErrors.SlowSourceText);
        }

        [Fact]
        public void TheServersOwnMessageWinsForOtherCodes()
        {
            var e = Answer(503, "{\"error\":{\"code\":\"channel_unavailable\",\"message\":\"Channel is down\"}}");
            Assert.Equal("Channel is down", PlaybackErrors.Message(e));
            var plain = Answer(500, "not json");
            Assert.Equal("Gone", PlaybackErrors.Message(plain));
        }

        [Fact]
        public void TryAgainOnlyWhereItCanHelp()
        {
            Assert.False(PlaybackErrors.CanRetry("stream_stopped"));
            Assert.False(PlaybackErrors.CanRetry("title_missing"));
            Assert.True(PlaybackErrors.CanRetry("channel_unavailable"));
            Assert.True(PlaybackErrors.CanRetry(null));
        }

        [Fact]
        public void TheSlowNoticeComesAfterTenSeconds()
        {
            Assert.False(PlaybackErrors.ShowSlowNotice(9_999));
            Assert.True(PlaybackErrors.ShowSlowNotice(10_000));
        }

        [Fact]
        public void EveryCodeHasItsOwnHeading()
        {
            Assert.Equal("Stream stopped", PlaybackErrors.Heading("stream_stopped"));
            Assert.Equal("Can't play this", PlaybackErrors.Heading(null));
        }
    }
}
