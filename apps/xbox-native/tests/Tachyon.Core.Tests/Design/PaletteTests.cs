using Tachyon.Core.Design;
using Xunit;

namespace Tachyon.Core.Tests.Design
{
    public class PaletteTests
    {
        [Theory]
        [InlineData("#A8B8FF", 0xFFA8B8FFu)]
        [InlineData("a8b8ff", 0xFFA8B8FFu)]
        [InlineData("#80F2F3F5", 0x80F2F3F5u)]
        [InlineData("  #000000 ", 0xFF000000u)]
        public void ParsesColours(string text, uint expected)
        {
            Assert.True(Palette.TryParse(text, out var argb));
            Assert.Equal(expected, argb);
        }

        [Theory]
        [InlineData(null)]
        [InlineData("")]
        [InlineData("red")]
        [InlineData("#12345")]
        [InlineData("#GGGGGG")]
        public void RejectsNonColours(string text)
        {
            Assert.False(Palette.TryParse(text, out _));
            Assert.Equal(0xFF123456u, Palette.ParseOr(text, 0xFF123456u));
        }

        [Fact]
        public void AccentsAreTheFourOffered()
        {
            Assert.Equal(new[] { "#A8B8FF", "#7FE3CC", "#FFC48A", "#FF9CCB" }, Palette.Accents);
            Assert.Equal("#7FE3CC", Palette.NormaliseAccent("7fe3cc"));
            Assert.Equal("#A8B8FF", Palette.NormaliseAccent("#123456"));
            Assert.Equal("#A8B8FF", Palette.NormaliseAccent(null));
        }

        [Fact]
        public void LerpBlendsEachChannel()
        {
            Assert.Equal(0xFF000000u, Palette.Lerp(0xFF000000, 0xFFFFFFFF, 0));
            Assert.Equal(0xFFFFFFFFu, Palette.Lerp(0xFF000000, 0xFFFFFFFF, 1));
            Assert.Equal(0xFF808080u, Palette.Lerp(0xFF000000, 0xFFFFFFFF, 0.5));
            Assert.Equal(0xFFFFFFFFu, Palette.Lerp(0xFF000000, 0xFFFFFFFF, 5));
        }

        [Fact]
        public void Badges()
        {
            Assert.Equal(0xFF60A5FAu, Palette.Badge("binge-ready"));
            Assert.Null(Palette.Badge("nope"));
            Assert.Null(Palette.Badge(null));
            Assert.Equal("New episode", Palette.BadgeLabel("new-episode"));
            Assert.Null(Palette.BadgeLabel(null));
        }
    }
}
