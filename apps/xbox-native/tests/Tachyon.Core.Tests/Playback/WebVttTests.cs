using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    // Ported from apps/android WebVttTest.kt
    public class WebVttTests
    {
        const string Vtt = "WEBVTT\n\n1\n00:00:01.000 --> 00:00:03.500\n<i>Hello</i> there\n\n00:01:02.250 --> 00:01:04.000 line:90%\nTwo\nlines &amp; more\n";

        [Fact]
        public void ParsesCuesWithHoursOptionalAndTagsGone()
        {
            var c = WebVtt.Parse(Vtt);
            Assert.Equal(2, c.Count);
            Assert.Equal(new Cue(1000, 3500, "Hello there"), c[0]);
            Assert.Equal(new Cue(62_250, 64_000, "Two\nlines & more"), c[1]);
            Assert.Equal(3_723_004L, WebVtt.Time("1:02:03.004"));
            Assert.Equal(62_500L, WebVtt.Time("01:02,5"));
        }

        [Fact]
        public void FindsWhatIsShowing()
        {
            var c = WebVtt.Parse(Vtt);
            Assert.Equal(new[] { c[0] }, WebVtt.At(c, 2000));
            Assert.Empty(WebVtt.At(c, 3500));
            Assert.Equal("Hello there", WebVtt.TextAt(c, 2000));
            Assert.Equal("", WebVtt.TextAt(c, 10_000));
        }

        [Fact]
        public void HandlesWindowsLineEndingsAndOverlap()
        {
            var c = WebVtt.Parse("WEBVTT\r\n\r\n00:00:01.000 --> 00:00:05.000\r\nA\r\n\r\n00:00:02.000 --> 00:00:03.000\r\nB\r\n");
            Assert.Equal("A\nB", WebVtt.TextAt(c, 2500));
        }

        [Fact]
        public void SkipsEmptyAndBackwardsCues()
        {
            Assert.Empty(WebVtt.Parse("WEBVTT\n\n00:00:03.000 --> 00:00:01.000\nX\n\n00:00:01.000 --> 00:00:02.000\n<b></b>\n"));
            Assert.Empty(WebVtt.Parse(null));
        }
    }
}
