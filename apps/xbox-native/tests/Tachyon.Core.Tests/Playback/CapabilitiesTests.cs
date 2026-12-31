using System.Linq;
using Tachyon.Core.Diagnostics;
using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    // Ported from apps/android CapabilitiesTest.kt, plus the Xbox rules (DTS / TrueHD / PGS are converted).
    public class CapabilitiesTests
    {
        [Fact]
        public void MapsDecodersToCodecNames()
        {
            var p = DeviceProfileBuilder.Build(new[] { "h264", "hevc", "av1" }, new[] { "ac3", "eac3", "opus" }, 2160, true);
            Assert.True(new[] { "h264", "hevc", "av1" }.All(p.VideoCodecs.Contains));
            Assert.DoesNotContain("vp9", p.VideoCodecs);
            Assert.True(new[] { "aac", "ac3", "eac3", "opus" }.All(p.AudioCodecs.Contains));
            Assert.Equal(new[] { "mp4", "mkv", "ts", "webm" }, p.Containers.ToArray());
            Assert.Equal(2160, p.MaxHeight);
            Assert.True(p.Hdr);
            Assert.True(p.Hls);
        }

        [Fact]
        public void AsksForStereoUnlessSurroundIsKept()
        {
            var p = DeviceProfileBuilder.Build(new[] { "h264" }, new[] { "ac3" }, 1080, false);
            Assert.Null(p.MaxAudioChannels);
            var stereo = DeviceProfileBuilder.WithSurround(p, false);
            Assert.Equal(2, stereo.MaxAudioChannels);
            Assert.Equal(p.AudioCodecs, stereo.AudioCodecs);
            Assert.Null(DeviceProfileBuilder.WithSurround(p, true).MaxAudioChannels);
            Assert.Null(p.MaxAudioChannels);   // the cached profile is not changed
            Assert.Equal(2, PlaySafety.Profile(stereo, PlaySafety.LightVideo).MaxAudioChannels);
        }

        [Fact]
        public void SurroundIsDecidedByTheChoiceAndOtherwiseByTheOutput()
        {
            Assert.True(SurroundChoice.OutputTakesSurround(6, false));
            Assert.True(SurroundChoice.OutputTakesSurround(8, false));
            Assert.True(SurroundChoice.OutputTakesSurround(2, true));    // Atmos / DTS:X for speakers
            Assert.False(SurroundChoice.OutputTakesSurround(2, false));
            Assert.False(SurroundChoice.OutputTakesSurround(0, false));  // not read
            Assert.True(SurroundChoice.Keep(null, true));
            Assert.False(SurroundChoice.Keep(null, false));
            Assert.True(SurroundChoice.Keep(true, false));
            Assert.False(SurroundChoice.Keep(false, true));
            Assert.StartsWith("Automatic (surround)", SurroundChoice.Note(null, true));
            Assert.StartsWith("Automatic (stereo)", SurroundChoice.Note(null, false));
            Assert.StartsWith("On:", SurroundChoice.Note(true, false));
            Assert.StartsWith("Off:", SurroundChoice.Note(false, true));
        }

        [Fact]
        public void AlwaysIncludesBaseline()
        {
            var p = DeviceProfileBuilder.Build(new string[0], new string[0], 1080, false);
            Assert.Equal(new[] { "h264" }, p.VideoCodecs.ToArray());
            Assert.Contains("aac", p.AudioCodecs);
            Assert.Contains("mp3", p.AudioCodecs);
            Assert.Equal(new[] { "mp4", "mkv", "ts" }, p.Containers.ToArray());
        }

        [Fact]
        public void DtsTrueHdAndPictureSubtitlesAreLeftToTheServer()
        {
            var p = DeviceProfileBuilder.Build(new[] { "hevc" }, new[] { "dts", "dts-hd", "truehd", "ac3" }, 2160, false);
            Assert.DoesNotContain("dts", p.AudioCodecs);
            Assert.DoesNotContain("dts-hd", p.AudioCodecs);
            Assert.DoesNotContain("truehd", p.AudioCodecs);
            Assert.Contains("ac3", p.AudioCodecs);
            Assert.DoesNotContain("pgs", p.Subtitles);
            Assert.Equal(new[] { "srt", "ass", "vtt" }, p.Subtitles.ToArray());
        }

        [Fact]
        public void ShortDisplaysKeepAtLeast480AndNoDuplicates()
        {
            var p = DeviceProfileBuilder.Build(new[] { "H264", "h264" }, new[] { "AAC", "aac" }, 0, false);
            Assert.Equal(480, p.MaxHeight);
            Assert.Single(p.VideoCodecs);
            Assert.Equal(1, p.AudioCodecs.Count(c => c == "aac"));
        }

        [Fact]
        public void ReadsMediaFoundationSubtypeGuids()
        {
            Assert.Equal("h264", CodecMap.VideoName("{34363248-0000-0010-8000-00AA00389B71}"));
            Assert.Equal("hevc", CodecMap.VideoName("{43564548-0000-0010-8000-00aa00389b71}"));
            Assert.Equal("av1", CodecMap.VideoName("{31305641-0000-0010-8000-00AA00389B71}"));
            Assert.Equal("vp9", CodecMap.VideoName("{30395056-0000-0010-8000-00AA00389B71}"));
            Assert.Equal("ac3", CodecMap.AudioName("{E06D802C-DB46-11CF-B4D1-00805F6CBBEA}"));
            Assert.Equal("eac3", CodecMap.AudioName("{A7FB87AF-2D02-42FB-A4D4-05CD93843BDD}"));
            Assert.Equal("aac", CodecMap.AudioName("{00001610-0000-0010-8000-00AA00389B71}"));
            Assert.Equal("dts", CodecMap.AudioName("{E06D8033-DB46-11CF-B4D1-00805F6CBBEA}"));
            Assert.Null(CodecMap.VideoName("{12345678-0000-0010-8000-00AA00389B71}"));
            Assert.Null(CodecMap.VideoName(null));
        }

        [Fact]
        public void ReadsDisplayNamesToo()
        {
            Assert.Equal("hevc", CodecMap.VideoName("H.265 Video Decoder (HEVC)"));
            Assert.Equal("h264", CodecMap.VideoName("H.264 Video Decoder"));
            Assert.Equal("eac3", CodecMap.AudioName("Dolby Digital Plus Decoder (E-AC-3)"));
            Assert.Equal("ac3", CodecMap.AudioName("Dolby Digital Decoder (AC-3)"));
            Assert.Equal("truehd", CodecMap.AudioName("Dolby TrueHD Decoder"));
        }
    }
}
