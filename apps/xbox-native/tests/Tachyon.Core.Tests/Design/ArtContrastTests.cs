using Tachyon.Core.Design;
using Xunit;

namespace Tachyon.Core.Tests.Design
{
    public class ArtContrastTests
    {
        [Fact]
        public void LuminanceOfBlackAndWhite()
        {
            Assert.Equal(0.0, ArtContrast.Luminance(0x000000), 6);
            Assert.Equal(1.0, ArtContrast.Luminance(0xFFFFFF), 4);
        }

        [Fact]
        public void LuminanceUsesWcagWeights()
        {
            // pure green is far brighter than pure blue
            Assert.True(ArtContrast.Luminance(0x00FF00) > ArtContrast.Luminance(0x0000FF));
            Assert.Equal(0.2126, ArtContrast.Luminance(0xFF0000), 4);
        }

        [Fact]
        public void DarkArtGetsTheLightestScrim()
        {
            Assert.Equal(ArtContrast.Min, ArtContrast.ScrimFor(0.0));
            Assert.Equal(ArtContrast.Min, ArtContrast.ScrimFor(0.16));
        }

        [Fact]
        public void BrightArtGetsAHeavyScrimButNeverMoreThanTheCap()
        {
            Assert.Equal(1.0 - 0.16 / 1.0, ArtContrast.ScrimFor(1.0), 6);
            Assert.InRange(ArtContrast.ScrimFor(1.0), ArtContrast.Min, ArtContrast.Max);
            Assert.Equal(ArtContrast.Max, ArtContrast.ScrimFor(10.0));
        }

        [Fact]
        public void ScrimLeavesWhiteTextReadable()
        {
            foreach (var l in new[] { 0.2, 0.4, 0.6, 0.8, 1.0 })
            {
                var left = l * (1 - ArtContrast.ScrimFor(l));
                Assert.True(ArtContrast.Ratio(1.0, left) >= 4.5, "luminance " + l);
            }
        }

        [Fact]
        public void BrightPatchCountsMoreThanTheAverage()
        {
            // three dark pixels and one white: the 75th percentile (white) wins over the average
            var px = new[] { 0x000000, 0x000000, 0x000000, 0xFFFFFF };
            Assert.Equal(1.0, ArtContrast.Of(px), 4);
            Assert.Equal(0.0, ArtContrast.Of(new int[0]));
        }

        [Fact]
        public void RatioIsSymmetricAndMaximalForBlackOnWhite()
        {
            Assert.Equal(21.0, ArtContrast.Ratio(1.0, 0.0), 6);
            Assert.Equal(ArtContrast.Ratio(0.3, 0.7), ArtContrast.Ratio(0.7, 0.3), 9);
        }
    }
}
