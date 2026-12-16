using Tachyon.Core.Design;
using Xunit;

namespace Tachyon.Core.Tests.Design
{
    public class PcInputTests
    {
        [Theory]
        [InlineData("Windows.Xbox", true)]
        [InlineData("windows.xbox", true)]
        [InlineData("Windows.Desktop", false)]
        [InlineData("Windows.Universal", false)]
        [InlineData("", false)]
        [InlineData(null, false)]
        public void The_console_is_told_from_the_pc(string family, bool xbox) => Assert.Equal(xbox, PcInputLogic.IsXbox(family));

        [Theory]
        [InlineData(false, "library", true)]
        [InlineData(false, "title", true)]
        [InlineData(false, "downloads", true)]
        [InlineData(false, "home", false)]
        [InlineData(false, "auth", false)]
        [InlineData(false, "profiles", false)]
        [InlineData(false, "player", false)]
        [InlineData(false, null, false)]
        [InlineData(true, "library", false)]
        [InlineData(true, "title", false)]
        public void The_back_button_is_for_the_mouse_only(bool xbox, string route, bool shown) => Assert.Equal(shown, PcInputLogic.ShowBackButton(xbox, route));

        [Fact]
        public void Sign_in_and_profiles_keep_backspace_and_clicks()
        {
            Assert.False(PcInputLogic.BackKeysApply("auth"));
            Assert.False(PcInputLogic.BackKeysApply("profiles"));
            Assert.True(PcInputLogic.BackKeysApply("title"));
            Assert.True(PcInputLogic.BackKeysApply("player"));
        }

        [Fact]
        public void The_wheel_moves_a_row_only_with_shift_or_a_sideways_wheel()
        {
            Assert.Equal(0, PcInputLogic.RowWheelDelta(120, false, false));   // plain wheel: the page scrolls
            Assert.Equal(-120, PcInputLogic.RowWheelDelta(120, true, false));
            Assert.Equal(120, PcInputLogic.RowWheelDelta(-120, true, false));
            Assert.Equal(-240, PcInputLogic.RowWheelDelta(-120, false, true, 2));
            Assert.Equal(120, PcInputLogic.RowWheelDelta(120, false, true));
            Assert.Equal(0, PcInputLogic.RowWheelDelta(0, true, true));
        }
    }
}
