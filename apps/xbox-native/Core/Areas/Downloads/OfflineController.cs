using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core.Playback;

namespace Tachyon.Core
{
    /// <summary>What a transfer copies: an address that already carries what the server needs (see <see cref="DownloadLogic.SourceUrl"/>).</summary>
    public sealed class TransferRequest
    {
        public string Url { get; set; }
        /// <summary>Full path of the file to write. A partly copied file there is continued, not started again.</summary>
        public string TargetPath { get; set; }
    }

    /// <summary>
    /// Copies one file from the server to disk. The app's one uses Windows' background downloader (it carries on while the
    /// app is suspended and resumes after a restart) and falls back to a plain resumable copy; tests use a fake.
    /// </summary>
    public interface IDownloadTransfer
    {
        /// <summary>Copies, reporting (bytes done, bytes in total or 0 when unknown). Returns the size on disk. Throws ApiException for a refusal (404, 403) and IOException or HttpRequestException for a broken connection.</summary>
        Task<long> CopyAsync(TransferRequest request, Action<long, long> progress, CancellationToken ct);
    }

    /// <summary>
    /// Asks the server for downloads, copies them in the background (two at a time), keeps the index, and sends progress
    /// that was watched offline once the network is back (OfflineController and DownloadWorker in Android's offline/Offline.kt).
    /// </summary>
    public sealed class OfflineController
    {
        readonly ApiClient api;
        readonly IDownloadTransfer transfer;
        readonly Func<Task<DeviceProfile>> profile;
        readonly Func<Task<long?>> freeBytes;
        readonly Func<DateTime> now;
        readonly object gate = new object();
        readonly Dictionary<string, CancellationTokenSource> running = new Dictionary<string, CancellationTokenSource>();

        public OfflineController(ApiClient api, OfflineStore store, IDownloadTransfer transfer, Func<Task<DeviceProfile>> profile,
            Func<Task<long?>> freeBytes = null, Func<DateTime> now = null)
        {
            this.api = api ?? throw new ArgumentNullException(nameof(api));
            Store = store ?? throw new ArgumentNullException(nameof(store));
            this.transfer = transfer ?? throw new ArgumentNullException(nameof(transfer));
            this.profile = profile ?? throw new ArgumentNullException(nameof(profile));
            this.freeBytes = freeBytes ?? (() => Task.FromResult<long?>(null));
            this.now = now ?? (() => DateTime.UtcNow);
        }

        public OfflineStore Store { get; }

        /// <summary>How long to wait between asking the server how a job is doing (tests use zero).</summary>
        public TimeSpan PollEvery { get; set; } = TimeSpan.FromSeconds(3);

        /// <summary>How long a retry waits after a broken connection (tests use zero).</summary>
        public TimeSpan RetryAfter { get; set; } = TimeSpan.FromSeconds(30);

        /// <summary>A message for the screen after a request fails (shown until the next request).</summary>
        public string LastError { get; private set; }

        public event Action LastErrorChanged;

        void SetError(string e) { LastError = e; LastErrorChanged?.Invoke(); }

        public bool IsRunning(string jobId) { lock (gate) return running.ContainsKey(jobId); }

        // ---- asking ----

        /// <summary>Asks the server to prepare a title at a quality and starts copying it once it is ready. Returns an error sentence, or null when it started.</summary>
        public async Task<string> RequestAsync(string titleId, string quality, string fileId = null, long? durationMs = null, long? positionMs = null, long? originalBytes = null)
        {
            SetError(null);
            var estimate = DownloadLogic.EstimateBytes(quality, durationMs, originalBytes);
            var free = await SafeFree().ConfigureAwait(false);
            var early = DownloadLogic.BudgetProblem(estimate, free);
            if (early != null) { SetError(early); return early; }

            ServerDownload job;
            try { job = await api.CreateDownloadAsync(titleId, quality, await profile().ConfigureAwait(false), fileId).ConfigureAwait(false); }
            catch (Exception e) { var m = Friendly.Message(e); SetError(m); return m; }
            if (job == null) { const string m = "The server didn't answer. Try again."; SetError(m); return m; }

            var existing = Store.Get(job.Id);
            var late = existing == null ? DownloadLogic.BudgetProblem(job.SizeBytes ?? job.EstimatedBytes, free) : null;
            if (late != null)
            {
                try { await api.DeleteDownloadAsync(job.Id).ConfigureAwait(false); } catch (Exception) { }
                SetError(late);
                return late;
            }
            if (existing == null)
            {
                Store.Put(new OfflineItem
                {
                    JobId = job.Id, TitleId = job.TitleId, Kind = job.Kind, Title = job.Title, Subtitle = job.Subtitle,
                    Bg = job.Art?.Bg ?? "#1A1E2A", Ink = job.Art?.Ink ?? "#F2F4F8", Quality = job.Quality,
                    SizeBytes = job.SizeBytes ?? job.EstimatedBytes ?? 0, DurationMs = job.DurationMs ?? durationMs,
                    PositionMs = positionMs ?? 0, AddedAt = new DateTimeOffset(now()).ToUnixTimeMilliseconds(),
                });
            }
            if (existing == null || !existing.Done) Start(job.Id);
            return null;
        }

        async Task<long?> SafeFree()
        {
            try { return await freeBytes().ConfigureAwait(false); } catch (Exception) { return null; }
        }

        /// <summary>After the app started: continues every copy that was not finished.</summary>
        public void ResumeAll()
        {
            foreach (var id in DownloadLogic.NextToStart(Store.Items(), new string[0], int.MaxValue)) Start(id);
        }

        /// <summary>Tries a failed download again.</summary>
        public void Retry(string jobId)
        {
            Store.Patch(jobId, i => { i.Phase = DownloadPhase.Preparing; i.Error = null; i.Progress = 0; });
            Start(jobId);
        }

        /// <summary>Stops, forgets and deletes a download, here and on the server.</summary>
        public void Remove(string jobId)
        {
            CancellationTokenSource cts;
            lock (gate) { running.TryGetValue(jobId, out cts); running.Remove(jobId); }
            if (cts != null) cts.Cancel();
            Store.Remove(jobId);
            var _ = Task.Run(async () => { try { await api.DeleteDownloadAsync(jobId).ConfigureAwait(false); } catch (Exception) { /* the server clears old jobs itself */ } });
        }

        // ---- the copy ----

        readonly SemaphoreSlim slots = new SemaphoreSlim(DownloadLogic.MaxRunning);

        /// <summary>Starts the copy of a job in the background (nothing happens when it is already running).</summary>
        public Task Start(string jobId)
        {
            CancellationTokenSource cts;
            lock (gate)
            {
                if (running.ContainsKey(jobId)) return Task.CompletedTask;
                cts = new CancellationTokenSource();
                running[jobId] = cts;
            }
            return Task.Run(() => RunAsync(jobId, cts));
        }

        async Task RunAsync(string jobId, CancellationTokenSource cts)
        {
            var ct = cts.Token;
            try
            {
                await slots.WaitAsync(ct).ConfigureAwait(false);
                try
                {
                    while (!ct.IsCancellationRequested)
                    {
                        var again = await RunOnceAsync(jobId, ct).ConfigureAwait(false);
                        if (!again) break;
                        await Task.Delay(RetryAfter, ct).ConfigureAwait(false);
                    }
                }
                finally { slots.Release(); }
            }
            catch (OperationCanceledException) { }
            catch (Exception e) { Fail(jobId, Friendly.Message(e)); }
            finally
            {
                lock (gate) { if (running.TryGetValue(jobId, out var c) && ReferenceEquals(c, cts)) running.Remove(jobId); }
                cts.Dispose();
            }
        }

        void Fail(string jobId, string message) => Store.Patch(jobId, i => { i.Phase = DownloadPhase.Failed; i.Error = message; });

        /// <summary>One pass: wait for the server, copy the file, copy the subtitles. True when the connection broke and it should be tried again.</summary>
        async Task<bool> RunOnceAsync(string jobId, CancellationToken ct)
        {
            var item = Store.Get(jobId);
            if (item == null || item.Done) return false;

            // 1. wait for the server (an original is ready at once)
            ServerDownload job = null;
            var deadline = now().AddMinutes(8);
            while (true)
            {
                ct.ThrowIfCancellationRequested();
                try { job = (await api.DownloadsAsync(ct).ConfigureAwait(false)).FirstOrDefault(j => j.Id == jobId); }
                catch (ApiException e) when (e.Status == 401) { return false; }
                catch (OperationCanceledException) when (ct.IsCancellationRequested) { throw; }
                catch (Exception) { return true; }
                var step = DownloadLogic.StepFor(job);
                if (step == DownloadLogic.ServerStep.Gone) { Fail(jobId, "The server no longer has this download"); return false; }
                if (step == DownloadLogic.ServerStep.Failed) { Fail(jobId, string.IsNullOrWhiteSpace(job.Error) ? "The server could not prepare it" : job.Error); return false; }
                if (step == DownloadLogic.ServerStep.Ready) break;
                var p = job.Progress;
                Store.Patch(jobId, i => { i.Phase = DownloadPhase.Preparing; i.Progress = p; });
                if (now() > deadline) return true;
                await Task.Delay(PollEvery, ct).ConfigureAwait(false);
            }

            // 2. copy the file, continuing a partial one
            var baseUrl = api.BaseUrl;
            var token = TokenFor();
            var url = job.FileUrl;
            var part = Store.PathOf(DownloadLogic.PartName(jobId, url));
            var final = Store.PathOf(DownloadLogic.VideoName(jobId, url));
            Store.Patch(jobId, i => { i.Phase = DownloadPhase.Downloading; i.Progress = 0; i.Error = null; if (job.SizeBytes.HasValue) i.SizeBytes = job.SizeBytes.Value; });
            try
            {
                long lastTicks = 0;
                await transfer.CopyAsync(new TransferRequest { Url = DownloadLogic.SourceUrl(baseUrl, url, token), TargetPath = part }, (done, total) =>
                {
                    if (total <= 0) return;
                    var ticks = Environment.TickCount;
                    if (ticks - lastTicks < 500 && done < total) return;
                    lastTicks = ticks;
                    var p = Math.Min(1.0, (double)done / total);
                    Store.Patch(jobId, i => i.Progress = p);
                }, ct).ConfigureAwait(false);
            }
            catch (OperationCanceledException) { throw; }
            catch (ApiException e) when (e.Status == 404 || e.Status == 403) { Fail(jobId, e.Message); return false; }
            catch (Exception) { return true; }

            ct.ThrowIfCancellationRequested();
            try
            {
                if (File.Exists(final)) File.Delete(final);
                File.Move(part, final);
            }
            catch (IOException) { return true; }

            // 3. subtitles (best effort: the video is usable without them)
            var subs = new List<LocalSub>();
            foreach (var s in job.Subtitles)
            {
                try
                {
                    var name = DownloadLogic.SubtitleName(jobId, s.Index);
                    await transfer.CopyAsync(new TransferRequest { Url = DownloadLogic.SourceUrl(baseUrl, s.Url, token), TargetPath = Store.PathOf(name) }, (a, b) => { }, ct).ConfigureAwait(false);
                    subs.Add(new LocalSub { Language = s.Language, Title = s.Title, File = name });
                }
                catch (OperationCanceledException) { throw; }
                catch (Exception) { /* leave this one out */ }
            }
            var size = new FileInfo(final).Length;
            var fileName = Path.GetFileName(final);
            Store.Patch(jobId, i => { i.Phase = DownloadPhase.Done; i.Progress = 1; i.File = fileName; i.SubtitleFiles = subs; i.SizeBytes = size; });
            return false;
        }

        string TokenFor() => TokenSource?.Invoke();

        /// <summary>The sign-in token, for addresses on the person's own server.</summary>
        public Func<string> TokenSource { get; set; }

        // ---- progress watched offline ----

        /// <summary>Watched on this device: remembered now, sent when the network is there.</summary>
        public Task WatchedAsync(string titleId, long positionMs, long? durationMs)
        {
            Store.RecordProgress(titleId, positionMs, DownloadLogic.Finished(positionMs, durationMs), now());
            return SyncProgressAsync();
        }

        /// <summary>Sends queued progress, oldest first. Stops at the first network failure, keeps what failed. Returns how many were sent.</summary>
        public async Task<int> SyncProgressAsync(CancellationToken ct = default(CancellationToken))
        {
            var sent = 0;
            foreach (var p in Store.Pending().OrderBy(x => x.At, StringComparer.Ordinal))
            {
                try
                {
                    await api.ReportOfflineProgressAsync(p.TitleId, p.PositionMs, p.Played, p.At, ct).ConfigureAwait(false);
                    Store.Ack(p);
                    sent++;
                }
                catch (OperationCanceledException) { throw; }
                catch (ApiException e)
                {
                    // the title is gone or no longer allowed: the report can never be delivered
                    if (e.Status == 404 || e.Status == 403) Store.Ack(p); else return sent;
                }
                catch (Exception) { return sent; }
            }
            return sent;
        }
    }
}
