using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    public class ConsoleCodecsTests
    {
        [Theory]
        [InlineData("Xbox One", false, false)]
        [InlineData("Xbox One S", true, false)]
        [InlineData("Xbox One X", true, true)]
        [InlineData("Xbox Series S", true, true)]
        [InlineData("Xbox Series X", true, true)]
        [InlineData("Xbox", true, false)]
        [InlineData(null, true, false)]
        public void Each_console_gets_its_own_list(string model, bool hevc, bool vp9)
        {
            var v = ConsoleCodecs.Video(model);
            Assert.Contains("h264", v);
            Assert.Equal(hevc, v.Contains("hevc"));
            Assert.Equal(vp9, v.Contains("vp9"));
            Assert.DoesNotContain("av1", v);
            Assert.DoesNotContain("eac3", ConsoleCodecs.Audio());
        }

        [Fact]
        public void Films_with_flac_play_as_they_are_and_only_ordinary_h264_does()
        {
            var p = DeviceProfileBuilder.Build(ConsoleCodecs.Video("Xbox Series X"), ConsoleCodecs.Audio(), 2160, true);
            Assert.Contains("flac", p.AudioCodecs);
            Assert.True(p.HardwareH264Only);
            Assert.True(Tachyon.Core.Diagnostics.PlaySafety.Profile(p, Tachyon.Core.Diagnostics.PlaySafety.LightVideo).HardwareH264Only);
        }
    }
}
