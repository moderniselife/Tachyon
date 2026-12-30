using System;
using System.Collections.Generic;
using Tachyon.Core;
using Tachyon.Core.Playback;
using Tachyon.Core.Diagnostics;
using Xunit;

namespace Tachyon.Core.Tests.Diagnostics
{
    public class PlayBreadcrumbTests
    {
        [Fact]
        public void The_note_says_how_the_file_reaches_the_player_and_what_is_in_it_and_nothing_private()
        {
            var s = new PlaySession
            {
                Method = "direct", Container = "mkv", Mime = "video/x-matroska", Url = "/stream/x?token=SECRET", Title = new PlayItem { Title = "A Private Title" },
                Video = new VideoInfo { Codec = "hevc", Width = 3840, Height = 2160, BitrateKbps = 40000 },
                Tracks = new List<PlayTrack> { new PlayTrack { Type = "audio", Codec = "eac3" } },
            };
            var note = PlayBreadcrumb.Describe(s, false, 125000, new DateTime(2026, 12, 20, 1, 2, 3, DateTimeKind.Utc));
            Assert.Equal("playing method=direct stream=file container=mkv mime=video/x-matroska video=hevc 3840x2160 40000kbps audio=eac3 from=125s at=2026-12-20T01:02:03Z", note);
            Assert.DoesNotContain("SECRET", note);
            Assert.DoesNotContain("Private", note);
            Assert.True(PlayBreadcrumb.WasPlaying(note));
        }

        [Fact]
        public void The_volume_note_gives_the_player_volume_and_what_the_server_measured()
        {
            Assert.Equal("volume start player=1.000 loudness=none audio=ac3", PlayBreadcrumb.Volume("start", 1.0, null, "ac3"));
            var l = new Loudness { IntegratedLufs = -14.24, TruePeakDb = -0.4, GainDb = -5.8 };
            Assert.Equal("volume end player=0.513 loudness=-14.2LUFS gain=-5.8dB audio=eac3", PlayBreadcrumb.Volume("end", 0.5129, l, "eac3"));
        }

        [Fact]
        public void Only_a_note_made_while_playing_counts()
        {
            Assert.False(PlayBreadcrumb.WasPlaying("running"));
            Assert.False(PlayBreadcrumb.WasPlaying(null));
        }
    }
}
