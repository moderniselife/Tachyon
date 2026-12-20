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
        public void Only_a_note_made_while_playing_counts()
        {
            Assert.False(PlayBreadcrumb.WasPlaying("running"));
            Assert.False(PlayBreadcrumb.WasPlaying(null));
        }
    }
}
