using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    // Ported from apps/android SubtitleTimingTest.kt
    public class SubtitleTimingTests
    {
        [Fact]
        public void Reads()
        {
            Assert.Equal("in sync", SubtitleTiming.Label(0));
            Assert.Equal("0.25 s later", SubtitleTiming.Label(250));
            Assert.Equal("1 s earlier", SubtitleTiming.Label(-1000));
        }

        [Fact]
        public void Nudges()
        {
            Assert.Equal(250, SubtitleTiming.Nudge(0, 250));
            Assert.Equal(0, SubtitleTiming.Nudge(750, 0));
            Assert.Equal(60_000, SubtitleTiming.Nudge(59_900, 250));
            Assert.Equal(-60_000, SubtitleTiming.Nudge(-59_900, -250));
        }

        [Fact]
        public void LaterMeansCuesAppearLater()
        {
            Assert.Equal(1_000, SubtitleTiming.CueTime(3_000, 2_000));
            Assert.Equal(4_000, SubtitleTiming.CueTime(3_000, -1_000));
        }
    }
}
