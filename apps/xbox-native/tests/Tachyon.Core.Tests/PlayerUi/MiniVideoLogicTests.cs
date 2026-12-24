using Tachyon.Core.Design;
using Xunit;

namespace Tachyon.Core.Tests.PlayerUi
{
    public class MiniVideoLogicTests
    {
        [Fact]
        public void OnlyAPcCanMinimiseAPlainVideo()
        {
            Assert.True(MiniVideoLogic.CanMinimise(false, false, false, false));
            Assert.False(MiniVideoLogic.CanMinimise(true, false, false, false));   // a console
            Assert.False(MiniVideoLogic.CanMinimise(false, true, false, false));   // a download
            Assert.False(MiniVideoLogic.CanMinimise(false, false, true, false));   // a watch party
            Assert.False(MiniVideoLogic.CanMinimise(false, false, false, true));   // an audiobook
        }

        [Fact]
        public void TheSizeFollowsTheWindowWithinLimits()
        {
            Assert.Equal(320, MiniVideoLogic.Size(800).Width);
            Assert.Equal(480, MiniVideoLogic.Size(3840).Width);
            var mid = MiniVideoLogic.Size(1400);
            Assert.Equal(392, mid.Width);
            Assert.Equal(220, mid.Height);
        }

        [Fact]
        public void ADragStaysInsideTheWindow()
        {
            var r = MiniVideoLogic.Clamp(-500, -500, 400, 225, 1280, 720);
            Assert.Equal(24, r.X);
            Assert.Equal(24, r.Y);
            r = MiniVideoLogic.Clamp(5000, 5000, 400, 225, 1280, 720);
            Assert.Equal(1280 - 400 - 24, r.X);
            Assert.Equal(720 - 225 - 24, r.Y);
            r = MiniVideoLogic.Clamp(300, 200, 400, 225, 1280, 720);
            Assert.Equal(300, r.X);
            Assert.Equal(200, r.Y);
        }

        [Fact]
        public void AWindowSmallerThanTheMiniPlayerKeepsItAtTheMargin()
        {
            var r = MiniVideoLogic.Clamp(100, 100, 400, 225, 300, 200);
            Assert.Equal(24, r.X);
            Assert.Equal(24, r.Y);
        }

        [Fact]
        public void ItStartsInTheBottomRightCorner()
        {
            var r = MiniVideoLogic.Start(1920, 1080);
            Assert.Equal(1920 - r.Width - 24, r.X);
            Assert.Equal(1080 - r.Height - 24, r.Y);
        }
    }
}
