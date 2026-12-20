using Tachyon.Core.Design;
using Xunit;

namespace Tachyon.Core.Tests.Design
{
    public class BackFocusTests
    {
        static readonly string[] Page = { "Play", "Heat, 1995", "Alien, 1979", "Heat, 1995", "See all" };

        [Fact]
        public void TheSameTitleInTwoRowsIsToldApart()
        {
            var second = BackFocus.Mark(Page, 3);
            Assert.Equal("Heat, 1995", second.Name);
            Assert.Equal(1, second.Nth);
            Assert.Equal(3, BackFocus.Find(Page, second));
            Assert.Equal(1, BackFocus.Find(Page, BackFocus.Mark(Page, 1)));
        }

        [Fact]
        public void ARebuiltPageWithAnotherRowStillFindsTheName()
        {
            var mark = BackFocus.Mark(Page, 3);
            // the second row is gone: the first card of that name is the best there is
            Assert.Equal(1, BackFocus.Find(new[] { "Play", "Heat, 1995", "See all" }, mark));
        }

        [Fact]
        public void NothingToGoByMeansNoMarkAndNoMove()
        {
            Assert.Null(BackFocus.Mark(new[] { "", "x" }, 0));
            Assert.Null(BackFocus.Mark(Page, 99));
            Assert.Equal(-1, BackFocus.Find(Page, null));
            Assert.Equal(-1, BackFocus.Find(new[] { "Play" }, new FocusMark("Gone", 0)));
        }
    }
}
