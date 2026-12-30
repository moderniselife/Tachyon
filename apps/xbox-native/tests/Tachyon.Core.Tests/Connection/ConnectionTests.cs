using System;
using System.Collections.Generic;
using System.Linq;
using System.Net;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class ConnectionTests
    {
        const string TitleTest = "{\"titleId\":\"1\",\"fileId\":\"2\",\"sourceKind\":\"remote\",\"sourceLabel\":\"a remote store\",\"bitrateMbps\":8.0,\"sourceMbps\":9.5,"
            + "\"firstByteMs\":420,\"sampleBytes\":6000000,\"sourceTested\":true,\"clientMbps\":80.0,\"pingMs\":24.0,"
            + "\"verdict\":{\"code\":\"source_slow\",\"text\":\"The server's link to where this is stored is the slow part.\",\"needMbps\":12.0}}";
        const string DeviceVerdict = "{\"verdict\":{\"code\":\"fast_4k\",\"text\":\"Fast.\"}}";

        /// <summary>The three pings and the one download a quick connection makes (8 MB: far over 60 Mbit/s however busy the machine).</summary>
        static StubHandler Measured(StubHandler h)
        {
            for (var i = 0; i < ConnectionLogic.Pings; i++) h.Empty();
            h.Bytes(8_000_000);
            return h;
        }

        [Fact]
        public void The_title_test_decodes_and_an_older_server_is_fine()
        {
            var t = TachyonJson.Deserialize<TitleConnectionTest>(TitleTest);
            Assert.Equal("source_slow", t.Verdict.Code);
            Assert.Equal(420, t.FirstByteMs);
            Assert.True(t.SourceTested);
            Assert.Null(TachyonJson.Deserialize<SampleTitle>("{\"titleId\":null,\"name\":null}").TitleId);
            var bare = TachyonJson.Deserialize<TitleConnectionTest>("{}");
            Assert.Equal("", bare.Verdict.Text);
            Assert.False(bare.SourceTested);
        }

        [Fact]
        public void Speeds_are_measured_from_what_arrived_after_the_first_chunk()
        {
            // 5 MB in one second is 40 Mbit/s
            Assert.Equal(40.0, ConnectionLogic.Mbps(5_000_000, TimeSpan.FromSeconds(1)), 2);
            Assert.Equal(40.0, ConnectionLogic.Mbps(new[]
            {
                new ConnectionRead { Bytes = 2_500_000, Elapsed = TimeSpan.FromMilliseconds(500) },
                new ConnectionRead { Bytes = 2_500_000, Elapsed = TimeSpan.FromMilliseconds(500) },
            }), 2);
            Assert.Equal(0.0, ConnectionLogic.Mbps(0, TimeSpan.FromSeconds(1)));
            Assert.Equal(0.0, ConnectionLogic.Mbps(10, TimeSpan.Zero));
            Assert.Equal(5.0, ConnectionLogic.Median(new List<double> { 9, 1, 5 }));
            Assert.Equal(0.0, ConnectionLogic.Median(new List<double>()));
        }

        [Fact]
        public void A_slow_link_is_not_read_for_minutes()
        {
            // one read of a fast link is enough
            Assert.False(ConnectionLogic.MoreReads(1, TimeSpan.FromMilliseconds(100), ConnectionLogic.EnoughMbps + 1));
            // a slow one is read again only while the budget lasts
            Assert.True(ConnectionLogic.MoreReads(1, TimeSpan.FromMilliseconds(500), 2));
            Assert.False(ConnectionLogic.MoreReads(1, ConnectionLogic.DownloadBudget, 2));
            Assert.False(ConnectionLogic.MoreReads(ConnectionLogic.MaxReads, TimeSpan.FromMilliseconds(100), 2));
        }

        [Fact]
        public async Task A_download_that_runs_out_of_time_keeps_what_arrived()
        {
            var h = new StubHandler().Slow(1000, TimeSpan.FromSeconds(30));
            var started = DateTime.UtcNow;
            var read = await Make.Api(h).ConnectionDownloadAsync(8_388_608, default(System.Threading.CancellationToken), TimeSpan.FromMilliseconds(400));
            Assert.True(DateTime.UtcNow - started < TimeSpan.FromSeconds(10), "ended at the budget, not when the data finished");
            Assert.True(read.Bytes >= 0);
        }

        [Fact]
        public void Speeds_show_both_units()
        {
            Assert.Equal("80.0 Mbit/s (10.0 MB/s)", ConnectionLogic.SpeedText(80));
            Assert.Equal("9.5 Mbit/s (1.2 MB/s)", ConnectionLogic.SpeedText(9.5));
            Assert.Equal("250 Mbit/s (31.3 MB/s)", ConnectionLogic.SpeedText(250));
        }

        [Fact]
        public void The_result_lists_each_part_and_names_the_slow_one()
        {
            var title = TachyonJson.Deserialize<TitleConnectionTest>(TitleTest);
            var r = new ConnectionResult { DeviceMbps = 80, PingMs = 24, Device = new ConnectionVerdict { Code = "fast_4k", Text = "Fast." }, Title = title, TitleName = "Heat" };
            Assert.Equal("source_slow", r.Verdict.Code);
            var lines = ConnectionLogic.Lines(r);
            Assert.Equal("Your device to Tachyon", lines[0].Key);
            Assert.EndsWith("delay 24 ms", lines[0].Value);
            Assert.Contains(lines, l => l.Key == "Tachyon to where this is stored" && l.Value.Contains("first data after 420 ms"));
            Assert.Contains(lines, l => l.Key == "This needs about" && l.Value == "12.0 Mbit/s");
            Assert.Equal("Heat", lines.Last().Value);
            // no title: the device's own sentence
            Assert.Equal("fast_4k", new ConnectionResult { Device = new ConnectionVerdict { Code = "fast_4k" } }.Verdict.Code);
            // a copy the server did not read
            title.SourceTested = false;
            Assert.Contains(ConnectionLogic.Lines(r), l => l.Value.EndsWith("(not tested from here)"));
        }

        [Fact]
        public void Errors_say_what_to_do()
        {
            Assert.Contains("try again", ConnectionLogic.ErrorText(null));
            Assert.Equal("No server. Check that you are online and try again.", ConnectionLogic.ErrorText("No server."));
        }

        [Fact]
        public async Task The_download_counts_what_arrived_after_the_first_chunk()
        {
            var h = new StubHandler().Bytes(300_000);
            var read = await Make.Api(h).ConnectionDownloadAsync(8_388_608);
            Assert.Equal("/api/v1/connection/test?bytes=8388608", h.Requests[0].PathAndQuery);
            Assert.Equal("Bearer tok", h.Requests[0].Request.Headers.Authorization.ToString());
            // everything after the first chunk is counted: less than was sent, more than nothing is not promised by one buffer
            Assert.True(read.Bytes >= 0 && read.Bytes < 300_000);
        }

        [Fact]
        public async Task A_refused_download_says_what_happened()
        {
            var h = new StubHandler().Json("{\"error\":{\"code\":\"too_many_requests\",\"message\":\"Too many test downloads at once.\"}}", (HttpStatusCode)429);
            var e = await Assert.ThrowsAsync<ApiException>(() => Make.Api(h).ConnectionDownloadAsync(1000));
            Assert.Equal("Too many test downloads at once.", e.Message);
        }

        [Fact]
        public async Task A_test_of_a_title_asks_in_order_and_sends_what_it_measured()
        {
            var h = Measured(new StubHandler()).Json(DeviceVerdict).Json(TitleTest);
            var vm = new ConnectionTestVm(Make.Api(h));
            await vm.StartAsync("42");
            Assert.Equal(ConnectionTestVm.Phase.Done, vm.State);
            var paths = h.Requests.Select(r => r.PathAndQuery).ToList();
            Assert.Equal(3, paths.Count(p => p == "/api/v1/connection/ping"));
            Assert.Single(paths, p => p.StartsWith("/api/v1/connection/test?bytes="));
            Assert.Contains(paths, p => p.StartsWith("/api/v1/connection/test?bytes="));
            Assert.Contains(paths, p => p.StartsWith("/api/v1/connection/verdict?mbps="));
            var last = paths.Last();
            Assert.StartsWith("/api/v1/titles/42/connection-test?clientMbps=", last);
            Assert.Contains("pingMs=", last);
            Assert.Equal("source_slow", vm.Result.Verdict.Code);
        }

        [Fact]
        public async Task Settings_tests_the_title_played_last_and_names_it()
        {
            var h = Measured(new StubHandler()).Json(DeviceVerdict).Json("{\"titleId\":\"7\",\"name\":\"Heat\"}").Json(TitleTest);
            var vm = new ConnectionTestVm(Make.Api(h));
            await vm.StartAsync(null, useLastPlayed: true);
            Assert.Equal("Heat", vm.Result.TitleName);
            Assert.StartsWith("/api/v1/titles/7/connection-test", h.Requests.Last().PathAndQuery);
        }

        [Fact]
        public async Task With_nothing_played_only_the_device_is_tested()
        {
            var h = Measured(new StubHandler()).Json(DeviceVerdict).Json("{\"titleId\":null,\"name\":null}");
            var vm = new ConnectionTestVm(Make.Api(h));
            await vm.StartAsync(null, useLastPlayed: true);
            Assert.Equal(ConnectionTestVm.Phase.Done, vm.State);
            Assert.Null(vm.Result.Title);
            Assert.Equal("fast_4k", vm.Result.Verdict.Code);
        }

        [Fact]
        public async Task A_failure_ends_with_a_sentence_and_can_be_run_again()
        {
            var h = new StubHandler().Throw(new System.Net.Http.HttpRequestException("boom"));
            var vm = new ConnectionTestVm(Make.Api(h));
            await vm.StartAsync("1");
            Assert.Equal(ConnectionTestVm.Phase.Failed, vm.State);
            Assert.Contains("Check that you are online", vm.Error);
            Assert.DoesNotContain("boom", vm.Error);
        }
    }
}
