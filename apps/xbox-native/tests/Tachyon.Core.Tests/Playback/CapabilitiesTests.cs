using System.Linq;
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
        public void Without_the_4K_permission_it_asks_for_1080p_in_SDR()
        {
            var p = DeviceProfileBuilder.Build(new[] { "h264", "hevc" }, new[] { "ac3" }, 2160, true, fourK: false);
            Assert.Equal(1080, p.MaxHeight);
            Assert.False(p.Hdr);
            Assert.Contains("hevc", p.VideoCodecs);
            Assert.Equal(720, DeviceProfileBuilder.Build(new string[0], new string[0], 720, false, fourK: false).MaxHeight);
        }

        [Fact]
        public void The_4K_permission_is_read_from_the_manifest()
        {
            const string with = "<Package xmlns='a' xmlns:rescap='b'><Capabilities><Capability Name='internetClient'/><rescap:Capability Name='hevcPlayback'/></Capabilities></Package>";
            Assert.True(FourKPermission.In(with));
            Assert.False(FourKPermission.In(with.Replace("<rescap:Capability Name='hevcPlayback'/>", "<!-- hevcPlayback -->")));
            Assert.False(FourKPermission.In("not a manifest"));
            Assert.False(FourKPermission.In(null));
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
