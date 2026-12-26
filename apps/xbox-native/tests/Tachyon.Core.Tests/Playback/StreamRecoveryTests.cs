using System.Collections.Generic;
using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    public class StreamRecoveryTests
    {
        static MediaVersion V(string id, int? kbps = null, long size = 0) { return new MediaVersion { FileId = id, BitrateKbps = kbps, Size = size }; }

        [Fact]
        public void PicksTheHeaviestLighterVersionNotTheFailedOne()
        {
            var vs = new List<MediaVersion> { V("remux", 24000), V("web", 9000), V("small", 3000) };
            var r = new StreamRecovery();
            r.RecordFailure("remux");
            Assert.Equal("web", r.Next(vs, "remux").FileId);
            r.RecordFailure("web");
            Assert.Equal("small", r.Next(vs, "web").FileId);
            r.RecordFailure("small");
            Assert.Null(r.Next(vs, "small"));
        }

        [Fact]
        public void ATruncatedSmallestFileFallsBackToTheLightestOther()
        {
            var vs = new List<MediaVersion> { V("cut", size: 110), V("hevc", size: 289), V("big", size: 900) };
            var r = new StreamRecovery();
            r.RecordFailure("cut");
            Assert.Equal("hevc", r.Next(vs, "cut").FileId);
        }

        [Fact]
        public void OneVersionHasNothingToTryAndOnlyOneAutomaticSwitch()
        {
            var r = new StreamRecovery();
            Assert.Null(r.Next(new List<MediaVersion> { V("only") }, "only"));
            Assert.True(r.CanRetryAutomatically);
            r.NoteAutomatic();
            Assert.False(r.CanRetryAutomatically);
            r.Reset();
            Assert.True(r.CanRetryAutomatically);
        }
    }
}
