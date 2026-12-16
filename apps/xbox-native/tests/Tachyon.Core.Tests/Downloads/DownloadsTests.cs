using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class DownloadLogicTests
    {
        [Fact]
        public void Sizes_read_in_decimal_units()
        {
            Assert.Equal("0 B", DownloadLogic.Size(0));
            Assert.Equal("999 B", DownloadLogic.Size(999));
            Assert.Equal("1.5 MB", DownloadLogic.Size(1_500_000));
            Assert.Equal("4.2 GB", DownloadLogic.Size(4_200_000_000));
        }

        [Fact]
        public void Estimates_follow_the_ladder()
        {
            Assert.Equal(7_000_000_000, DownloadLogic.EstimateBytes("original", 1000, 7_000_000_000));
            Assert.Null(DownloadLogic.EstimateBytes("original", 1000));
            Assert.Null(DownloadLogic.EstimateBytes("high", null));
            Assert.Null(DownloadLogic.EstimateBytes("odd", 1000));
            // 8128 kbit/s for an hour, 3% over
            Assert.Equal((long)Math.Round(8128 * 1000.0 / 8 * 3600 * 1.03), DownloadLogic.EstimateBytes("high", 3_600_000));
        }

        [Theory]
        [InlineData(0, 100_000, false)]
        [InlineData(91_000, 100_000, false)]
        [InlineData(92_000, 100_000, true)]
        public void Watched_at_92_percent(long pos, long dur, bool done) => Assert.Equal(done, DownloadLogic.Finished(pos, dur));

        [Fact]
        public void A_long_film_is_watched_three_minutes_from_the_end()
        {
            Assert.True(DownloadLogic.Finished(7_000_000 - 170_000, 7_000_000));
            Assert.False(DownloadLogic.Finished(5_600_000, 7_000_000));
            Assert.False(DownloadLogic.Finished(5, null));
        }

        [Fact]
        public void Status_says_where_each_one_is()
        {
            Assert.Equal("Waiting for the server", DownloadLogic.Status(new OfflineItem { Phase = DownloadPhase.Preparing }));
            Assert.Equal("Server is preparing 40%", DownloadLogic.Status(new OfflineItem { Phase = DownloadPhase.Preparing, Progress = 0.4 }));
            Assert.Equal("Downloading 7%", DownloadLogic.Status(new OfflineItem { Phase = DownloadPhase.Downloading, Progress = 0.07 }));
            Assert.Equal("Failed: no space", DownloadLogic.Status(new OfflineItem { Phase = DownloadPhase.Failed, Error = "no space" }));
            Assert.Equal("On this device", DownloadLogic.Status(new OfflineItem { Phase = DownloadPhase.Done, File = "a.mp4" }));
        }

        [Fact]
        public void File_names_start_with_the_job_and_are_safe()
        {
            Assert.Equal("j1.mkv", DownloadLogic.VideoName("j1", "/api/v1/downloads/j1/file.mkv?token=x"));
            Assert.Equal("j1.mp4", DownloadLogic.VideoName("j1", "/api/v1/downloads/j1/file?token=x"));
            Assert.Equal("j1.mp4.part", DownloadLogic.PartName("j1", "/x"));
            Assert.Equal("j1.3.vtt", DownloadLogic.SubtitleName("j1", 3));
            Assert.Equal("dotdotslash.mp4", DownloadLogic.VideoName("../dotdot/slash", "/x"));
            Assert.True(DownloadLogic.BelongsTo("j1", "j1.mp4.part"));
            Assert.True(DownloadLogic.BelongsTo("j1", "j1.2.vtt"));
            Assert.False(DownloadLogic.BelongsTo("j1", "j10.mp4"));
            Assert.False(DownloadLogic.BelongsTo("j1", "index.json"));
        }

        [Fact]
        public void The_list_puts_unfinished_first_then_sorts_by_title()
        {
            var list = DownloadLogic.Sorted(new[]
            {
                new OfflineItem { JobId = "a", Title = "Zed", Phase = DownloadPhase.Done, File = "a.mp4" },
                new OfflineItem { JobId = "b", Title = "Alpha", Phase = DownloadPhase.Done, File = "b.mp4" },
                new OfflineItem { JobId = "c", Title = "Mid", Phase = DownloadPhase.Downloading },
            });
            Assert.Equal(new[] { "c", "b", "a" }, list.Select(i => i.JobId).ToArray());
        }

        [Fact]
        public void The_summary_counts_what_is_on_the_device()
        {
            var items = new[]
            {
                new OfflineItem { JobId = "a", Phase = DownloadPhase.Done, File = "a.mp4", SizeBytes = 2_000_000_000 },
                new OfflineItem { JobId = "b", Phase = DownloadPhase.Downloading, SizeBytes = 5_000_000_000 },
            };
            Assert.Equal("1 on this device, 2.0 GB", DownloadLogic.Summary(items, true));
            Assert.Equal("Offline: downloads still play  ·  1 on this device, 2.0 GB", DownloadLogic.Summary(items, false));
            Assert.Equal("", DownloadLogic.Summary(new OfflineItem[0], true));
        }

        [Fact]
        public void Two_copies_run_at_once_oldest_first()
        {
            var items = new[]
            {
                new OfflineItem { JobId = "late", AddedAt = 30 },
                new OfflineItem { JobId = "early", AddedAt = 10 },
                new OfflineItem { JobId = "mid", AddedAt = 20 },
                new OfflineItem { JobId = "done", AddedAt = 1, Phase = DownloadPhase.Done, File = "x" },
                new OfflineItem { JobId = "bad", AddedAt = 2, Phase = DownloadPhase.Failed },
            };
            Assert.Equal(new[] { "early", "mid" }, DownloadLogic.NextToStart(items, new string[0]).ToArray());
            Assert.Equal(new[] { "mid" }, DownloadLogic.NextToStart(items, new[] { "early" }).ToArray());
            Assert.Empty(DownloadLogic.NextToStart(items, new[] { "early", "mid" }));
        }

        [Fact]
        public void The_server_step_follows_its_state()
        {
            Assert.Equal(DownloadLogic.ServerStep.Gone, DownloadLogic.StepFor(null));
            Assert.Equal(DownloadLogic.ServerStep.Wait, DownloadLogic.StepFor(new ServerDownload { State = "preparing" }));
            Assert.Equal(DownloadLogic.ServerStep.Wait, DownloadLogic.StepFor(new ServerDownload { State = "ready" })); // no file address yet
            Assert.Equal(DownloadLogic.ServerStep.Ready, DownloadLogic.StepFor(new ServerDownload { State = "ready", FileUrl = "/f" }));
            Assert.Equal(DownloadLogic.ServerStep.Failed, DownloadLogic.StepFor(new ServerDownload { State = "failed" }));
        }

        [Fact]
        public void The_storage_budget_keeps_two_gigabytes_free()
        {
            Assert.Null(DownloadLogic.BudgetProblem(5_000_000_000, 7_000_000_000));
            var problem = DownloadLogic.BudgetProblem(5_000_000_000, 6_000_000_000);
            Assert.Contains("5.0 GB", problem);
            Assert.Contains("4.0 GB", problem);
            Assert.Null(DownloadLogic.BudgetProblem(null, 1));       // size unknown: let it through
            Assert.Null(DownloadLogic.BudgetProblem(5_000_000_000, null)); // free space unknown: let it through
        }

        [Fact]
        public void The_token_only_goes_to_the_persons_own_server()
        {
            Assert.Equal("http://srv:8790/api/v1/downloads/1/file?token=t", DownloadLogic.SourceUrl("http://srv:8790", "/api/v1/downloads/1/file", "t"));
            Assert.Equal("http://srv:8790/api/v1/downloads/1/file?token=own", DownloadLogic.SourceUrl("http://srv:8790", "/api/v1/downloads/1/file?token=own", "t"));
            var elsewhere = DownloadLogic.SourceUrl("http://srv:8790", "https://cdn.example.com/f.mp4", "t");
            Assert.Equal("https://cdn.example.com/f.mp4", elsewhere);
            Assert.DoesNotContain("token", elsewhere);
        }
    }

    public class DownloadsControllerTests : IDisposable
    {
        readonly string dir = Path.Combine(Path.GetTempPath(), "tachyon-dl-" + Guid.NewGuid().ToString("N"));
        public void Dispose() { try { Directory.Delete(dir, true); } catch (IOException) { } }

        sealed class FakeTransfer : IDownloadTransfer
        {
            public readonly List<TransferRequest> Requests = new List<TransferRequest>();
            public Func<TransferRequest, Task> Behaviour;
            public async Task<long> CopyAsync(TransferRequest r, Action<long, long> progress, CancellationToken ct)
            {
                lock (Requests) Requests.Add(r);
                if (Behaviour != null) await Behaviour(r);
                else File.WriteAllText(r.TargetPath, "data");
                progress(4, 4);
                return new FileInfo(r.TargetPath).Length;
            }
        }

        static string Job(string state, string id = "j1", double progress = 0, bool file = true) =>
            @"{""id"":""" + id + @""",""titleId"":""t1"",""kind"":""episode"",""title"":""Show"",""subtitle"":""S01 E02"",""quality"":""high"",""state"":""" + state + @""",""progress"":" +
            progress.ToString(System.Globalization.CultureInfo.InvariantCulture) + @",""sizeBytes"":1000,""art"":{""bg"":""#112233"",""ink"":""#FFFFFF""}" +
            (file ? @",""fileUrl"":""/api/v1/downloads/" + id + @"/file.mkv?token=tok"",""subtitles"":[{""index"":2,""language"":""eng"",""title"":""English"",""url"":""/api/v1/downloads/" + id + @"/subtitles/2.vtt?token=tok""}]" : "") + "}";

        (OfflineController c, FakeTransfer t, PathStub s) Make(PathStub server, long? free = null, Func<DateTime> now = null)
        {
            var t = new FakeTransfer();
            var c = new OfflineController(server.Api(), new OfflineStore(dir), t, () => Task.FromResult(new DeviceProfile()), () => Task.FromResult(free), now)
            {
                PollEvery = TimeSpan.Zero, RetryAfter = TimeSpan.Zero, TokenSource = () => "tok",
            };
            return (c, t, server);
        }

        static async Task Until(Func<bool> done)
        {
            for (var i = 0; i < 400 && !done(); i++) await Task.Delay(10);
            Assert.True(done(), "timed out");
        }

        [Fact]
        public async Task A_download_is_asked_for_copied_and_kept()
        {
            var server = new PathStub()
                .On("POST", "/titles/t1/downloads", Job("preparing", file: false), HttpStatusCode.Created)
                .On("GET", "/downloads", "[" + Job("ready") + "]");
            var (c, t, _) = Make(server);
            Assert.Null(await c.RequestAsync("t1", "high", durationMs: 600_000));
            await Until(() => c.Store.Get("j1")?.Done == true);

            var item = c.Store.Get("j1");
            Assert.Equal("Show", item.Title);
            Assert.Equal("#112233", item.Bg);
            Assert.Equal("j1.mkv", item.File);
            Assert.True(File.Exists(c.Store.FileOf(item)));
            Assert.False(File.Exists(c.Store.PathOf("j1.mkv.part")));   // the partial file became the video
            Assert.Single(item.SubtitleFiles);
            Assert.Equal("j1.2.vtt", item.SubtitleFiles[0].File);
            Assert.Equal(4, item.SizeBytes);                            // the size on disk, not the estimate
            Assert.Equal("http://srv:8790/api/v1/downloads/j1/file.mkv?token=tok", t.Requests[0].Url);
            Assert.EndsWith("j1.mkv.part", t.Requests[0].TargetPath);
            var body = server.To("POST", "/titles/t1/downloads").Single().Body;
            Assert.Contains("\"quality\":\"high\"", body);
            Assert.Contains("\"profile\"", body);
        }

        [Fact]
        public async Task It_waits_for_the_server_to_prepare_it()
        {
            var polls = 0;
            var server = new PathStub()
                .On("POST", "/titles/t1/downloads", Job("preparing", file: false), HttpStatusCode.Created)
                .On("GET", "/downloads", s => ++polls < 3 ? "[" + Job("preparing", progress: 0.5, file: false) + "]" : "[" + Job("ready") + "]");
            var (c, _, _) = Make(server);
            await c.RequestAsync("t1", "high");
            await Until(() => c.Store.Get("j1")?.Done == true);
            Assert.True(polls >= 3);
        }

        [Fact]
        public async Task A_job_the_server_failed_shows_why()
        {
            var failed = Job("failed", file: false).Replace("\"state\"", "\"error\":\"the download cache is full\",\"state\"");
            var server = new PathStub().On("POST", "/titles/t1/downloads", failed, HttpStatusCode.Created).On("GET", "/downloads", "[" + failed + "]");
            var (c, t, _) = Make(server);
            await c.RequestAsync("t1", "high");
            await Until(() => c.Store.Get("j1")?.Failed == true);
            Assert.Equal("the download cache is full", c.Store.Get("j1").Error);
            Assert.Empty(t.Requests);
        }

        [Fact]
        public async Task A_job_gone_from_the_server_fails()
        {
            var server = new PathStub().On("POST", "/titles/t1/downloads", Job("preparing", file: false), HttpStatusCode.Created).On("GET", "/downloads", "[]");
            var (c, _, _) = Make(server);
            await c.RequestAsync("t1", "high");
            await Until(() => c.Store.Get("j1")?.Failed == true);
            Assert.Equal("Failed: The server no longer has this download", DownloadLogic.Status(c.Store.Get("j1")));
        }

        [Fact]
        public async Task A_broken_connection_is_tried_again_and_the_partial_file_is_kept()
        {
            var server = new PathStub().On("POST", "/titles/t1/downloads", Job("ready"), HttpStatusCode.Created).On("GET", "/downloads", "[" + Job("ready") + "]");
            var (c, t, _) = Make(server);
            var attempts = 0;
            t.Behaviour = async r =>
            {
                if (++attempts == 1) { File.WriteAllText(r.TargetPath, "da"); throw new IOException("connection lost"); }
                Assert.Equal("da", File.ReadAllText(r.TargetPath));     // the second try finds what the first left
                File.WriteAllText(r.TargetPath, "data");
                await Task.CompletedTask;
            };
            await c.RequestAsync("t1", "high");
            await Until(() => c.Store.Get("j1")?.Done == true);
            Assert.True(attempts >= 2);
        }

        [Fact]
        public async Task A_refused_copy_fails_for_good()
        {
            var server = new PathStub().On("POST", "/titles/t1/downloads", Job("ready"), HttpStatusCode.Created).On("GET", "/downloads", "[" + Job("ready") + "]");
            var (c, t, _) = Make(server);
            t.Behaviour = r => throw new ApiException(403, "forbidden", "Not allowed");
            await c.RequestAsync("t1", "high");
            await Until(() => c.Store.Get("j1")?.Failed == true);
            Assert.Equal("Not allowed", c.Store.Get("j1").Error);
        }

        [Fact]
        public async Task Not_enough_space_stops_before_and_after_asking()
        {
            var server = new PathStub().On("POST", "/titles/t1/downloads", Job("preparing", file: false).Replace("\"sizeBytes\":1000", "\"sizeBytes\":9000000000"), HttpStatusCode.Created)
                .On("DELETE", "/downloads/j1", s => (HttpStatusCode.NoContent, (string)null));
            var (c, _, _) = Make(server, free: 3_000_000_000);
            // the estimate (a one hour 1080p download is about 3.8 GB) already does not fit
            var early = await c.RequestAsync("t1", "high", durationMs: 3_600_000);
            Assert.Contains("isn't enough space", early);
            Assert.Empty(server.Requests);
            Assert.Equal(early, c.LastError);
            // no estimate to go on: the server's size says no, and the job is taken back
            var late = await c.RequestAsync("t1", "high");
            Assert.Contains("isn't enough space", late);
            Assert.Empty(c.Store.Items());
            await Until(() => server.To("DELETE", "/downloads/j1").Any());
        }

        [Fact]
        public async Task A_server_error_becomes_a_sentence()
        {
            var server = new PathStub().On("POST", "/titles/t1/downloads", @"{""error"":{""code"":""x"",""message"":""Transcoding is turned off.""}}", HttpStatusCode.Forbidden);
            var (c, _, _) = Make(server);
            var e = await c.RequestAsync("t1", "low");
            Assert.False(string.IsNullOrWhiteSpace(e));
            Assert.Empty(c.Store.Items());
        }

        [Fact]
        public async Task Removing_stops_the_copy_and_deletes_every_file()
        {
            var server = new PathStub().On("POST", "/titles/t1/downloads", Job("ready"), HttpStatusCode.Created).On("GET", "/downloads", "[" + Job("ready") + "]")
                .On("DELETE", "/downloads/j1", s => (HttpStatusCode.NoContent, (string)null));
            var (c, t, _) = Make(server);
            t.Behaviour = async r => { File.WriteAllText(r.TargetPath, "da"); await Task.Delay(Timeout.Infinite, CancellationToken.None).ConfigureAwait(false); };
            await c.RequestAsync("t1", "high");
            await Until(() => File.Exists(c.Store.PathOf("j1.mkv.part")));
            // a finished neighbour with a similar name must stay
            File.WriteAllText(c.Store.PathOf("j10.mp4"), "other");
            c.Remove("j1");
            Assert.Null(c.Store.Get("j1"));
            Assert.False(File.Exists(c.Store.PathOf("j1.mkv.part")));
            Assert.True(File.Exists(c.Store.PathOf("j10.mp4")));
            await Until(() => server.To("DELETE", "/downloads/j1").Any());
        }

        [Fact]
        public void The_list_survives_a_restart()
        {
            var a = new OfflineStore(dir);
            a.Put(new OfflineItem { JobId = "j1", TitleId = "t1", Title = "Film", Phase = DownloadPhase.Done, File = "j1.mp4", SubtitleFiles = new List<LocalSub> { new LocalSub { File = "j1.2.vtt", Language = "eng" } } });
            var b = new OfflineStore(dir);
            var i = b.Get("j1");
            Assert.True(i.Done);
            Assert.Equal("eng", i.SubtitleFiles[0].Language);
            Assert.Equal("j1", b.ForTitle("t1").JobId);
            Assert.Null(b.FileOf(i)); // the video is gone from disk: nothing to play
        }

        [Fact]
        public void A_broken_index_starts_empty()
        {
            Directory.CreateDirectory(dir);
            File.WriteAllText(Path.Combine(dir, "index.json"), "{nope");
            Assert.Empty(new OfflineStore(dir).Items());
        }

        [Fact]
        public async Task Resume_continues_what_was_not_finished()
        {
            var server = new PathStub().On("GET", "/downloads", "[" + Job("ready") + "]");
            var (c, _, _) = Make(server);
            c.Store.Put(new OfflineItem { JobId = "j1", TitleId = "t1", Title = "Show", Phase = DownloadPhase.Downloading, Progress = 0.3 });
            c.Store.Put(new OfflineItem { JobId = "bad", TitleId = "t2", Title = "Bad", Phase = DownloadPhase.Failed });
            c.ResumeAll();
            await Until(() => c.Store.Get("j1")?.Done == true);
            Assert.True(c.Store.Get("bad").Failed);
        }

        [Fact]
        public async Task Progress_watched_offline_is_kept_and_sent_when_the_network_is_back()
        {
            var up = false;
            var server = new PathStub();
            server.On("POST", "/titles/t1/progress-offline", s => up ? (HttpStatusCode.NoContent, (string)null) : (HttpStatusCode.ServiceUnavailable, "{}"));
            var (c, _, _) = Make(server, now: () => new DateTime(2026, 5, 1, 12, 0, 0, DateTimeKind.Utc));
            c.Store.Put(new OfflineItem { JobId = "j1", TitleId = "t1", DurationMs = 1_000_000, Phase = DownloadPhase.Done, File = "j1.mp4" });

            await c.WatchedAsync("t1", 400_000, 1_000_000);
            Assert.Single(c.Store.Pending());
            Assert.Equal(400_000, c.Store.Get("j1").PositionMs);
            Assert.False(c.Store.Get("j1").Played);
            Assert.Equal("2026-05-01T12:00:00.000Z", c.Store.Pending()[0].At);

            await c.WatchedAsync("t1", 950_000, 1_000_000);              // the newer report replaces the older one
            Assert.Single(c.Store.Pending());
            Assert.True(c.Store.Get("j1").Played);
            Assert.Equal(0, c.Store.Get("j1").PositionMs);

            up = true;
            Assert.Equal(1, await c.SyncProgressAsync());
            Assert.Empty(c.Store.Pending());
            var body = server.To("POST", "/titles/t1/progress-offline").Last().Body;
            Assert.Contains("\"played\":true", body);
            Assert.Contains("\"at\":\"2026-05-01T12:00:00.000Z\"", body);
        }

        [Fact]
        public async Task A_report_for_a_title_the_server_no_longer_has_is_dropped()
        {
            var server = new PathStub().On("POST", "/titles/t1/progress-offline", @"{""error"":{""message"":""gone""}}", HttpStatusCode.NotFound);
            var (c, _, _) = Make(server);
            c.Store.RecordProgress("t1", 10, false, DateTime.UtcNow);
            await c.SyncProgressAsync();
            Assert.Empty(c.Store.Pending());
        }

        [Fact]
        public void The_screen_follows_the_store()
        {
            var (c, _, _) = Make(new PathStub());
            var vm = new DownloadsVm(c);
            var changed = new List<string>();
            vm.PropertyChanged += (s, e) => changed.Add(e.PropertyName);
            Assert.Empty(vm.Items);
            c.Store.Put(new OfflineItem { JobId = "j1", Title = "Film", Phase = DownloadPhase.Done, File = "f.mp4", SizeBytes = 1_000_000_000 });
            Assert.Single(vm.Items);
            Assert.Contains("Items", changed);
            Assert.Contains("Summary", changed);
            Assert.Equal("1 on this device, 1.0 GB", vm.Summary);
            vm.Online = false;
            Assert.StartsWith("Offline: downloads still play", vm.Summary);
            vm.Dispose();
        }

        [Fact]
        public void Rows_have_plain_words()
        {
            var i = new OfflineItem { Title = "Show", Subtitle = "S01 E02", Quality = "medium", SizeBytes = 2_500_000_000, DurationMs = 4_500_000, Played = true, Phase = DownloadPhase.Done, File = "x" };
            Assert.Equal("Medium · 2.5 GB · 1h 15m · Watched", DownloadsVm.Meta(i));
            Assert.Equal("Show  S01 E02", DownloadsVm.Describe(i));
            Assert.Equal("Remove from this device?", DownloadsVm.ConfirmTitle(i));
            i.Phase = DownloadPhase.Downloading; i.File = null;
            Assert.Equal("Cancel this download?", DownloadsVm.ConfirmTitle(i));
            Assert.Equal("Cancel download", DownloadsVm.ConfirmAction(i));
            Assert.Equal(0.5, DownloadsVm.Watched(new OfflineItem { Phase = DownloadPhase.Done, File = "x", DurationMs = 100, PositionMs = 50 }));
            Assert.Equal(0, DownloadsVm.Watched(new OfflineItem { Phase = DownloadPhase.Done, File = "x", DurationMs = 100, PositionMs = 50, Played = true }));
        }
    }
}
