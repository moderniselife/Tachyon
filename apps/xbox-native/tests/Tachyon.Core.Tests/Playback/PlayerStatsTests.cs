using System.Collections.Generic;
using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    public class PlayerStatsTests
    {
        static PlaySession Session() => new PlaySession
        {
            Id = "abcd-1234-efgh-5678",
            Title = new PlayItem { Title = "A Film" },
            Container = "mkv",
            Tracks = new List<PlayTrack> { new PlayTrack { Index = 2, Type = "audio", Codec = "eac3", Language = "eng", IsDefault = true } },
            Video = new VideoInfo { Codec = "hevc", Width = 3840, Height = 2160, BitrateKbps = 20000 },
            SourceLabel = "Real Drive · indexed",
            FileId = "f1",
            Versions = new List<MediaVersion> { new MediaVersion { FileId = "f1", Label = "4K HDR10 · Remux", Hdr = "hdr10", AudioChannels = 6 } },
            Method = "transcode",
            HlsUrl = "https://example.invalid/hls?token=secret",
            Url = "https://example.invalid/hls?token=secret",
            Reasons = new List<string> { "The video is HEVC and this device cannot decode it" },
        };

        [Fact]
        public void ThroughputAveragesWhatWasDownloadedAndForgetsOldPieces()
        {
            var m = new ThroughputMeter(5_000);
            Assert.Null(m.BitsPerSecond(0));
            m.Add(0, 100, 0);
            m.Add(500_000, 1000, 0);
            m.Add(2_000_000, 1000, 9_000);
            Assert.Equal(16_000_000L, m.BitsPerSecond(9_000));
        }

        [Fact]
        public void StallsCountOnceAndIncludeOneStillGoingOn()
        {
            var c = new StallCounter();
            c.Begin(1000); c.Begin(1500); c.End(3000); c.Begin(5000);
            Assert.Equal(2, c.Count);
            Assert.Equal(3000L, c.TotalAt(6000));
        }

        [Fact]
        public void BufferAheadUsesTheRangeHoldingThePlayhead()
        {
            var r = new List<KeyValuePair<long, long>> { new KeyValuePair<long, long>(0, 10_000), new KeyValuePair<long, long>(20_000, 60_000) };
            Assert.Equal(35_000L, PlayerStats.BufferAheadMs(r, 25_000));
            Assert.Equal(0L, PlayerStats.BufferAheadMs(r, 15_000));
        }

        [Fact]
        public void LabelsAreShortAndPlain()
        {
            Assert.Equal("12.4 Mbps", PlayerStats.Rate(12_400_000));
            Assert.Equal("850 kbps", PlayerStats.Rate(850_000));
            Assert.Equal("–", PlayerStats.Rate(null));
            Assert.Equal("stereo", PlayerStats.Channels(2));
            Assert.Equal("5.1", PlayerStats.Channels(6));
            Assert.Equal("7.1", PlayerStats.Channels(8));
            Assert.Equal("abcd1234", PlayerStats.ShortSession("abcd-1234-efgh-5678"));
        }

        [Fact]
        public void PanelShowsWhatHowAndHowItIsGoingWithNoAddresses()
        {
            var live = new LiveStats { PlayerName = "MediaPlayer", ThroughputBps = 30_000_000, LevelBps = 8_000_000, BufferAheadMs = 12_340, Stalls = 1, StalledMs = 2500, App = "Xbox 1.0.0" };
            var text = PlayerStats.Text(PlayerStats.Sections(Session(), live));
            foreach (var line in new[] { "Video: HEVC · 3840×2160", "HDR: HDR10", "Audio: EAC3 · ENG · 5.1", "Mode: Transcode", "Network speed: 30.0 Mbps", "Stream needs: 8.0 Mbps", "Buffer ahead: 12.3 s", "Stalls: 1 (2.5 s)", "Last error: None", "Session: abcd1234" })
                Assert.Contains(line, text);
            Assert.DoesNotMatch("https?:|token|secret|abcd-1234", text);
        }

        [Fact]
        public void TheTvSignalAndTheAppWindowAreTwoRows()
        {
            var rows = new Dictionary<string, string>();
            foreach (var sec in PlayerStats.Sections(Session(), new LiveStats { Screen = "1920×1080", Output = "3840×2160" }))
                foreach (var r in sec.Rows) rows[r.Key] = r.Value;
            Assert.Equal("3840×2160", rows["Display output"]);
            Assert.Equal("1920×1080", rows["App window"]);
            Assert.False(rows.ContainsKey("Screen"));
        }
    }
}
