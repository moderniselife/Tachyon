using System;
using System.Diagnostics;
using System.Globalization;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    // The connection test (the web app's api/connection.ts, Android's ApiClient connection calls).
    public partial class ApiClient
    {
        static readonly TimeSpan ConnectionTitleTimeout = ConnectionLogic.TitleTestBudget;

        /// <summary>GET /connection/ping: an empty answer, to time the round trip.</summary>
        public Task ConnectionPingAsync(CancellationToken ct = default(CancellationToken))
            => GetAsync<object>("/connection/ping", ct: ct);

        /// <summary>GET /connection/verdict: what a device speed means on its own.</summary>
        public async Task<ConnectionVerdict> ConnectionVerdictAsync(double mbps, int pingMs, CancellationToken ct = default(CancellationToken))
        {
            var r = await GetAsync<DeviceVerdictReply>("/connection/verdict", Query(
                "mbps", mbps.ToString("0.00", CultureInfo.InvariantCulture), "pingMs", pingMs.ToString(CultureInfo.InvariantCulture)), ct: ct).ConfigureAwait(false);
            return r?.Verdict ?? new ConnectionVerdict();
        }

        /// <summary>GET /connection/sample-title: the title this profile played last.</summary>
        public async Task<SampleTitle> ConnectionSampleTitleAsync(CancellationToken ct = default(CancellationToken))
            => await GetAsync<SampleTitle>("/connection/sample-title", ct: ct).ConfigureAwait(false) ?? new SampleTitle();

        /// <summary>GET /titles/{id}/connection-test: the server reads a short sample from where the file is stored.</summary>
        public Task<TitleConnectionTest> TitleConnectionTestAsync(string titleId, double clientMbps, int pingMs, CancellationToken ct = default(CancellationToken))
            => GetAsync<TitleConnectionTest>("/titles/" + Uri.EscapeDataString(titleId) + "/connection-test", Query(
                "clientMbps", clientMbps.ToString("0.00", CultureInfo.InvariantCulture), "pingMs", pingMs.ToString(CultureInfo.InvariantCulture)),
                timeout: ConnectionTitleTimeout, ct: ct);

        /// <summary>
        /// GET /connection/test: downloads that many bytes of test data and says how many arrived after the first chunk and how
        /// long they took (the wait for the first byte is the delay, not the speed). With a budget the download ends
        /// there and what arrived counts; leaving (ct cancelled) hangs up at once.
        /// </summary>
        public async Task<ConnectionRead> ConnectionDownloadAsync(long bytes, CancellationToken ct = default(CancellationToken), TimeSpan? budget = null)
        {
            var c = conn();
            var server = (c.BaseUrl ?? "").TrimEnd('/');
            if (server.Length == 0) throw new InvalidOperationException("No server address is set.");
            var url = server + "/api/v1/connection/test?bytes=" + bytes.ToString(CultureInfo.InvariantCulture);
            using (var req = new HttpRequestMessage(HttpMethod.Get, url))
            {
                if (!string.IsNullOrEmpty(c.Token)) req.Headers.Authorization = new AuthenticationHeaderValue("Bearer", c.Token);
                if (!string.IsNullOrEmpty(c.ProfileId)) req.Headers.TryAddWithoutValidation("X-Tachyon-Profile", c.ProfileId);
                req.Headers.TryAddWithoutValidation("X-Tachyon-Client", ClientName);
                using (var cts = CancellationTokenSource.CreateLinkedTokenSource(ct))
                {
                    cts.CancelAfter(budget ?? RequestTimeout);
                    var after = 0L;
                    Stopwatch watch = null;
                    try
                    {
                        using (var resp = await http.SendAsync(req, HttpCompletionOption.ResponseHeadersRead, cts.Token).ConfigureAwait(false))
                        {
                            if (!resp.IsSuccessStatusCode)
                            {
                                var text = await resp.Content.ReadAsStringAsync().ConfigureAwait(false);
                                throw ErrorFrom((int)resp.StatusCode, text);
                            }
                            using (var stream = await resp.Content.ReadAsStreamAsync().ConfigureAwait(false))
                            {
                                var buf = new byte[64 * 1024];
                                while (true)
                                {
                                    var n = await stream.ReadAsync(buf, 0, buf.Length, cts.Token).ConfigureAwait(false);
                                    if (n <= 0) break;
                                    if (watch == null) watch = Stopwatch.StartNew(); else after += n;
                                }
                                return new ConnectionRead { Bytes = after, Elapsed = watch == null ? TimeSpan.Zero : watch.Elapsed };
                            }
                        }
                    }
                    catch (OperationCanceledException) when (!ct.IsCancellationRequested)
                    {
                        // the budget ran out part way: what arrived counts
                        if (budget.HasValue && watch != null) return new ConnectionRead { Bytes = after, Elapsed = watch.Elapsed };
                        throw new TimeoutException("The server took too long to send the test data.");
                    }
                }
            }
        }
    }
}
