using System;
using System.IO;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core;
using Windows.Networking.BackgroundTransfer;
using Windows.Storage;
using Windows.Web;

namespace Tachyon.XboxNative.DownloadScreens
{
    /// <summary>
    /// Copies a file with Windows' background downloader, which carries on while the app is suspended, picks a connection back up by
    /// itself and can be joined again after the app restarts (a download still running under the same target file is attached to,
    /// not started again). A partly copied file left by a broken connection is continued with a plain ranged request, and the same
    /// copy is the way out on a device where the background downloader is not available.
    /// </summary>
    internal sealed class BackgroundTransfer : IDownloadTransfer
    {
        public async Task<long> CopyAsync(TransferRequest request, Action<long, long> progress, CancellationToken ct)
        {
            var target = request.TargetPath;
            var have = File.Exists(target) ? new FileInfo(target).Length : 0L;
            try
            {
                DownloadOperation running = await FindRunningAsync(target);
                if (running != null || have == 0)
                    return await ViaBackgroundDownloaderAsync(request, running, progress, ct);
            }
            catch (OperationCanceledException) { throw; }
            catch (ApiException) { throw; }
            catch (Exception)
            {
                // not available here, or it failed half way: the ranged copy carries on from what is on disk
            }
            return await ViaHttpAsync(request, progress, ct);
        }

        static async Task<DownloadOperation> FindRunningAsync(string target)
        {
            var current = await BackgroundDownloader.GetCurrentDownloadsAsync();
            foreach (var op in current)
                if (string.Equals(op.ResultFile.Path, target, StringComparison.OrdinalIgnoreCase)) return op;
            return null;
        }

        static async Task<long> ViaBackgroundDownloaderAsync(TransferRequest request, DownloadOperation op, Action<long, long> progress, CancellationToken ct)
        {
            var handler = new Progress<DownloadOperation>(d => progress((long)d.Progress.BytesReceived, (long)d.Progress.TotalBytesToReceive));
            try
            {
                if (op == null)
                {
                    var folder = await StorageFolder.GetFolderFromPathAsync(Path.GetDirectoryName(request.TargetPath));
                    var file = await folder.CreateFileAsync(Path.GetFileName(request.TargetPath), CreationCollisionOption.ReplaceExisting);
                    op = new BackgroundDownloader { CostPolicy = BackgroundTransferCostPolicy.Default }.CreateDownload(new Uri(request.Url), file);
                    await op.StartAsync().AsTask(ct, handler);
                }
                else await op.AttachAsync().AsTask(ct, handler);
            }
            catch (OperationCanceledException) { throw; }
            catch (Exception e)
            {
                var status = BackgroundTransferError.GetStatus(e.HResult);
                if (status == WebErrorStatus.NotFound) throw new ApiException(404, "not_found", "The server no longer has this file.");
                if (status == WebErrorStatus.Forbidden || status == WebErrorStatus.Unauthorized) throw new ApiException(403, "forbidden", "The server won't let this device copy that file.");
                throw;
            }
            var info = op.GetResponseInformation();
            if (info != null && (int)info.StatusCode >= 400)
            {
                var code = (int)info.StatusCode;
                if (code == 404 || code == 403 || code == 401) throw new ApiException(code == 401 ? 403 : code, "http_" + code, "The server refused this download.");
                throw new HttpRequestException("The server answered " + code + ".");
            }
            return new FileInfo(request.TargetPath).Length;
        }

        static async Task<long> ViaHttpAsync(TransferRequest request, Action<long, long> progress, CancellationToken ct)
        {
            var target = request.TargetPath;
            var have = File.Exists(target) ? new FileInfo(target).Length : 0L;
            using (var http = new HttpClient { Timeout = System.Threading.Timeout.InfiniteTimeSpan })
            using (var req = new HttpRequestMessage(HttpMethod.Get, request.Url))
            {
                if (have > 0) req.Headers.Range = new RangeHeaderValue(have, null);
                using (var resp = await http.SendAsync(req, HttpCompletionOption.ResponseHeadersRead, ct).ConfigureAwait(false))
                {
                    var code = (int)resp.StatusCode;
                    if (code == 416) return have; // asked past the end: what is there is already whole
                    if (code == 404 || code == 403 || code == 401) throw new ApiException(code == 401 ? 403 : code, "http_" + code, "The server refused this download.");
                    resp.EnsureSuccessStatusCode();
                    var append = code == 206 && have > 0;
                    var start = append ? have : 0L;
                    var total = resp.Content.Headers.ContentLength.HasValue ? start + resp.Content.Headers.ContentLength.Value : 0L;
                    var done = start;
                    using (var input = await resp.Content.ReadAsStreamAsync().ConfigureAwait(false))
                    using (var output = new FileStream(target, append ? FileMode.Append : FileMode.Create, FileAccess.Write, FileShare.Read))
                    {
                        var buffer = new byte[64 * 1024];
                        int n;
                        long lastReport = 0;
                        while ((n = await input.ReadAsync(buffer, 0, buffer.Length, ct).ConfigureAwait(false)) > 0)
                        {
                            await output.WriteAsync(buffer, 0, n, ct).ConfigureAwait(false);
                            done += n;
                            if (done - lastReport >= 256 * 1024) { lastReport = done; progress(done, total); }
                        }
                    }
                    progress(done, Math.Max(total, done));
                    return done;
                }
            }
        }
    }
}
