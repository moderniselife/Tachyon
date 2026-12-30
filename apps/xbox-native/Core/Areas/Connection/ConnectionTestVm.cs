using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>
    /// The connection test: this device to the server (delay and download speed), then, for a title, the server to where that
    /// title is stored. The server says which part is slow. Used by Settings, the title page's "Test playback connection" and the player.
    /// </summary>
    public sealed class ConnectionTestVm : Observable
    {
        public enum Phase { Idle, Running, Done, Failed }

        readonly ApiClient api;
        CancellationTokenSource cts;
        Phase state = Phase.Idle;
        string line = "";
        ConnectionResult result;
        string error;

        public ConnectionTestVm(ApiClient api) { this.api = api; }

        public Phase State { get => state; private set => Set(ref state, value); }
        /// <summary>What it is doing now, while running.</summary>
        public string Line { get => line; private set => Set(ref line, value); }
        public ConnectionResult Result { get => result; private set => Set(ref result, value); }
        /// <summary>A plain sentence when it could not finish.</summary>
        public string Error { get => error; private set => Set(ref error, value); }

        /// <summary>Tests the link to titleId, or to the title played last when useLastPlayed.</summary>
        public async Task StartAsync(string titleId, bool useLastPlayed = false)
        {
            if (State == Phase.Running) return;
            var mine = new CancellationTokenSource();
            cts = mine;
            var ct = mine.Token;
            Error = null;
            State = Phase.Running;
            try
            {
                Line = "Measuring the delay…";
                var pings = new List<double>();
                var pingWatch = Stopwatch.StartNew();
                while (pings.Count < ConnectionLogic.Pings && (pings.Count == 0 || pingWatch.Elapsed < ConnectionLogic.PingBudget))
                {
                    var t = Stopwatch.StartNew();
                    await api.ConnectionPingAsync(ct).ConfigureAwait(false);
                    pings.Add(t.Elapsed.TotalMilliseconds);
                }
                var ping = ConnectionLogic.Median(pings);
                Line = "Measuring the download speed…";
                var began = Stopwatch.StartNew();
                var reads = new List<ConnectionRead>();
                var mbps = 0.0;
                while (reads.Count == 0 || ConnectionLogic.MoreReads(reads.Count, began.Elapsed, mbps))
                {
                    var left = ConnectionLogic.DownloadBudget - began.Elapsed;
                    if (left < TimeSpan.FromMilliseconds(300)) left = TimeSpan.FromMilliseconds(300);
                    reads.Add(await api.ConnectionDownloadAsync(8L * 1024 * 1024, ct, left).ConfigureAwait(false));
                    mbps = ConnectionLogic.Mbps(reads);
                }
                var pingMs = (int)Math.Round(ping);
                var device = await api.ConnectionVerdictAsync(mbps, pingMs, ct).ConfigureAwait(false);
                var id = titleId;
                string name = null;
                if (string.IsNullOrEmpty(id) && useLastPlayed)
                {
                    var last = await api.ConnectionSampleTitleAsync(ct).ConfigureAwait(false);
                    id = last.TitleId;
                    name = last.Name;
                }
                TitleConnectionTest title = null;
                if (!string.IsNullOrEmpty(id))
                {
                    Line = "Testing the server’s link to where this is stored…";
                    title = await api.TitleConnectionTestAsync(id, mbps, pingMs, ct).ConfigureAwait(false);
                }
                if (ct.IsCancellationRequested) return;
                Result = new ConnectionResult { DeviceMbps = mbps, PingMs = ping, Device = device, Title = title, TitleName = name };
                State = Phase.Done;
            }
            catch (OperationCanceledException)
            {
                if (ReferenceEquals(cts, mine)) State = Phase.Idle;
            }
            catch (Exception e)
            {
                if (ct.IsCancellationRequested) return;
                Error = ConnectionLogic.ErrorText(e is ApiException ? e.Message : (e is TimeoutException || e is InvalidOperationException ? e.Message : null));
                State = Phase.Failed;
            }
        }

        /// <summary>Stops a running test and goes back to the start.</summary>
        public void Cancel()
        {
            cts?.Cancel();
            State = Phase.Idle;
        }
    }
}
