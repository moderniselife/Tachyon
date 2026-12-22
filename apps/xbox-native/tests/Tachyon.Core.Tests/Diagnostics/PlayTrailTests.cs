using System;
using System.Collections.Generic;
using Tachyon.Core.Diagnostics;
using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Diagnostics
{
    public class PlayTrailTests
    {
        static readonly DateTime T0 = new DateTime(2026, 12, 22, 8, 0, 0, DateTimeKind.Utc);

        [Fact]
        public void The_last_line_is_where_the_app_ended()
        {
            var t = new PlayTrail(T0);
            t.Add("play pressed", T0, "300/1024 MB");
            t.Add("creating the\nmedia player", T0.AddSeconds(1.5), null);
            Assert.Equal("playing since 2026-12-22T08:00:00Z\n+0.00s [300/1024 MB] play pressed\n+1.50s creating the media player", t.Text);
            Assert.Equal("+1.50s creating the media player", PlayTrail.LastStep(t.Text));
            Assert.True(PlayBreadcrumb.WasPlaying(t.Text));
            Assert.Equal("+1.50s creating the media player", PlayTrail.Tail(t.Text, 1));
        }

        [Fact]
        public void A_long_session_keeps_its_first_and_last_steps()
        {
            var t = new PlayTrail(T0);
            for (var i = 0; i < 500; i++) t.Add("step " + i, T0.AddSeconds(i), null);
            Assert.Contains(" step 0\n", t.Text);
            Assert.EndsWith(" step 499", t.Text);
            Assert.Contains("(440 steps left out)", t.Text);
        }

        [Fact]
        public void A_crash_on_play_steps_down_and_anything_else_does_not()
        {
            Assert.Equal(PlaySafety.PlainScreen, PlaySafety.After(PlaySafety.Normal, "playing since x\n+1s state Buffering"));
            Assert.Equal(PlaySafety.LightVideo, PlaySafety.After(PlaySafety.PlainScreen, "playing since x"));
            Assert.Equal(PlaySafety.LightVideo, PlaySafety.After(PlaySafety.LightVideo, "playing since x"));
            Assert.Equal(PlaySafety.Normal, PlaySafety.After(PlaySafety.Normal, null));
            Assert.Equal(PlaySafety.Normal, PlaySafety.After(PlaySafety.Normal, "playing since x\n+21s " + PlayTrail.PlayingWell));
        }

        [Fact]
        public void A_crash_while_a_screen_opens_is_told_apart_from_one_while_playing()
        {
            var note = PlayBreadcrumb.Opening("newhot", "510/1024 MB", "1.0.223.0");
            Assert.Equal("opening newhot [510/1024 MB] version 1.0.223.0", note);
            Assert.True(PlayBreadcrumb.WasOpening(note));
            Assert.False(PlayBreadcrumb.WasPlaying(note));
            Assert.False(PlayBreadcrumb.WasOpening("running"));
            Assert.Equal(PlaySafety.Normal, PlaySafety.After(PlaySafety.Normal, note));
        }

        [Fact]
        public void The_lightest_step_asks_for_1080p_h264_without_hdr()
        {
            var full = new DeviceProfile { Containers = new List<string> { "mkv" }, VideoCodecs = new List<string> { "hevc", "h264" }, AudioCodecs = new List<string> { "eac3" }, MaxHeight = 2160, Hdr = true, Hls = true };
            Assert.Same(full, PlaySafety.Profile(full, PlaySafety.PlainScreen));
            var light = PlaySafety.Profile(full, PlaySafety.LightVideo);
            Assert.Equal(new[] { "h264" }, light.VideoCodecs);
            Assert.Equal(1080, light.MaxHeight);
            Assert.False(light.Hdr);
        }
    }
}
