using Tachyon.Core.Design;
using Xunit;

namespace Tachyon.Core.Tests.Design
{
    public class CalmScrollTests
    {
        [Fact]
        public void ItemInsideTheComfortableZoneDoesNotScroll()
        {
            // viewport 1000, margin 120: an item at 300..500 is comfortable
            Assert.Equal(0, CalmScroll.Distance(300, 200, 1000));
        }

        [Fact]
        public void ItemBelowTheZoneScrollsJustEnough()
        {
            // item 900..1100 pokes past the lower edge of the zone (880): move 220 forward
            Assert.Equal(220, CalmScroll.Distance(900, 200, 1000), 6);
        }

        [Fact]
        public void ItemAboveTheZoneScrollsBack()
        {
            Assert.Equal(-170, CalmScroll.Distance(-50, 200, 1000), 6);
        }

        [Fact]
        public void ItemTallerThanTheZoneAlignsItsStartOnlyWhenOffScreen()
        {
            Assert.Equal(0, CalmScroll.Distance(150, 900, 1000));
            Assert.Equal(-130, CalmScroll.Distance(-10, 900, 1000), 6);
        }
    }
}
