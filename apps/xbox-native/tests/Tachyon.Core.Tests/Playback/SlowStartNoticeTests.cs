using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    public class SlowStartNoticeTests
    {
        [Fact]
        public void NothingIsSaidInTheFirstFiveSeconds()
        {
            Assert.Null(SlowStartNotice.Message(0, false));
            Assert.Null(SlowStartNotice.Message(4_999, true));
        }

        [Fact]
        public void TheFirstNoticeComesAtFiveSeconds()
        {
            Assert.Equal("Still starting. This can take up to a minute on a slow connection.", SlowStartNotice.Message(5_000, false));
            Assert.Equal("Still starting. This can take up to a minute on a slow connection.", SlowStartNotice.Message(19_999, false));
        }

        [Fact]
        public void AHeavyFileSaysSoFirst()
        {
            var text = SlowStartNotice.Message(5_000, true);
            Assert.StartsWith("This is a 4K HDR file, so it can take longer to start.", text);
            Assert.EndsWith("Still starting. This can take up to a minute on a slow connection.", text);
        }

        [Fact]
        public void TheStrongerNoticeComesAtTwentySeconds()
        {
            var want = "Still working. Large 4K or HDR files take longer, and a slow connection makes it worse. You can keep waiting or go back.";
            Assert.Equal(want, SlowStartNotice.Message(20_000, false));
            Assert.Equal(want, SlowStartNotice.Message(90_000, true));
        }

        [Fact]
        public void HeavyMeansFourKOrAnyHdr()
        {
            Assert.True(SlowStartNotice.IsHeavy(2160, null));
            Assert.True(SlowStartNotice.IsHeavy(1080, "HDR10"));
            Assert.True(SlowStartNotice.IsHeavy(null, "Dolby Vision"));
            Assert.False(SlowStartNotice.IsHeavy(1080, "SDR"));
            Assert.False(SlowStartNotice.IsHeavy(null, null));
            Assert.False(SlowStartNotice.IsHeavy(1080, ""));
        }
    }
}
