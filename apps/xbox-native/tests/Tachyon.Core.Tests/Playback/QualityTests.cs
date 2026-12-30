using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Threading.Tasks;
using Newtonsoft.Json;
using Tachyon.Core;
using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    public class QualityTests
    {
        [Fact]
        public void Unknown_settings_are_auto()
        {
            Assert.Equal("auto", PlayerQuality.Parse(null));
            Assert.Equal("auto", PlayerQuality.Parse("ultra"));
            Assert.Equal("medium", PlayerQuality.Parse("medium"));
        }

        [Fact]
        public void An_older_server_sends_no_quality()
        {
            var s = JsonConvert.DeserializeObject<PlaySession>("{\"id\":\"s1\"}");
            Assert.Null(s.Quality);
            Assert.False(PlayerQuality.Advisable(null));
            Assert.Equal("auto", PlayerQuality.Chosen(null));
            Assert.Empty(PlayerQuality.Rows(null));
        }

        [Fact]
        public void A_session_the_server_lowered_is_still_auto_and_has_the_way_back_first()
        {
            var q = new PlayQuality { Setting = "high", Level = "high", Automatic = true, Options = new List<QualityOption> { new QualityOption { Id = "original", Label = "Original" }, new QualityOption { Id = "high", Label = "High (1080p)" } } };
            Assert.Equal("auto", PlayerQuality.Chosen(q));
            Assert.True(PlayerQuality.Advisable(q));
            var rows = PlayerQuality.Rows(q);
            Assert.Equal(PlayerQuality.BackToOriginal, rows[0].Id);
            Assert.True(rows.Single(r => r.Id == "auto").Selected);
            Assert.False(PlayerQuality.Advisable(new PlayQuality { Setting = "original" }));
            Assert.Equal("Playing in lower quality to keep it smooth.", PlayerQuality.Line(q, null));
            Assert.Equal("calm", PlayerQuality.Line(q, "calm"));
            Assert.Null(PlayerQuality.Line(new PlayQuality(), null));
        }

        [Fact]
        public void Only_long_freezes_are_stalls_and_totals_run_on()
        {
            var m = new StallMeter();
            m.Begin(1000); Assert.False(m.End(1800));
            m.Begin(5000); Assert.True(m.End(9000));
            int n; long ms;
            m.Totals(10_000, out n, out ms); Assert.Equal(1, n); Assert.Equal(4000, ms);
            m.Begin(20_000);
            m.Totals(32_000, out n, out ms); Assert.Equal(2, n); Assert.Equal(16_000, ms);
            m.Cancel();
            m.Totals(40_000, out n, out ms); Assert.Equal(1, n);
        }

        [Fact]
        public async Task The_play_request_and_the_quality_report_carry_their_fields()
        {
            var t = new FakeTransport { Answer = (m, u) => u.EndsWith("/quality") ? "{\"action\":\"lower\",\"level\":\"medium\",\"cause\":\"connection\"}" : "{\"id\":\"s1\"}" };
            var api = new ApiClient("http://tachyon.lan:8790/") { PlaybackTransport = t };
            await api.PlayAsync("t1", new DeviceProfile(), quality: "auto", qualityReason: "connection");
            Assert.Contains("\"quality\":\"auto\"", t.Calls[0].Body);
            Assert.Contains("\"qualityReason\":\"connection\"", t.Calls[0].Body);
            var a = await api.SessionQualityAsync("s1", new QualityReport { Stalls = 2, BufferingMs = 9000, BandwidthKbps = 5000, BufferAheadMs = 1200 });
            Assert.Equal("lower", a.Action);
            Assert.Equal("medium", a.Level);
            Assert.EndsWith("/sessions/s1/quality", t.Calls[1].Url);
            Assert.Contains("\"bandwidthKbps\":5000", t.Calls[1].Body);
        }
    }
}
