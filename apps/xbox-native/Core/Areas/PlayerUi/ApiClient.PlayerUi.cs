// Two small calls the player screen needs that no other area has: is the server answering (up, slow or down), and is an
// update restart about to happen. Ported from apps/android .../data/ApiClient.kt (serverUp, restartNotice).
using System;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core.PlayerUi;

namespace Tachyon.Core
{
    public partial class ApiClient
    {
        sealed class PlayerServerNotice { public long? RestartAt { get; set; } }

        static readonly TimeSpan PlayerHealthTimeout = TimeSpan.FromSeconds(10);

        /// <summary>GET /server/notice: when the server restarts for an update (unix seconds), or null when it is not about to (or cannot be asked).</summary>
        public async Task<long?> PlayerRestartNoticeAsync(CancellationToken ct = default(CancellationToken))
        {
            try
            {
                var n = await PlaybackSendAsync<PlayerServerNotice>(HttpMethod.Get, "/server/notice", null, QuickTimeout, ct).ConfigureAwait(false);
                return n == null ? null : n.RestartAt;
            }
            catch (Exception) when (!ct.IsCancellationRequested) { return null; }
        }

        /// <summary>GET /server/notice with the update vote, or null when the server cannot be asked.</summary>
        public async Task<Tachyon.Core.PlayerUi.ServerNoticeAnswer> PlayerServerNoticeAsync(CancellationToken ct = default(CancellationToken))
        {
            try { return await PlaybackSendAsync<Tachyon.Core.PlayerUi.ServerNoticeAnswer>(HttpMethod.Get, "/server/notice", null, QuickTimeout, ct).ConfigureAwait(false); }
            catch (Exception) when (!ct.IsCancellationRequested) { return null; }
        }

        /// <summary>GET /update/poll: the vote and what this account chose. Null when signed out or nothing waits.</summary>
        public async Task<Tachyon.Core.PlayerUi.UpdatePollAnswer> PlayerUpdatePollAsync(CancellationToken ct = default(CancellationToken))
        {
            try { return await PlaybackSendAsync<Tachyon.Core.PlayerUi.UpdatePollAnswer>(HttpMethod.Get, "/update/poll", null, QuickTimeout, ct).ConfigureAwait(false); }
            catch (Exception) when (!ct.IsCancellationRequested) { return null; }
        }

        /// <summary>POST /update/vote. Null when the vote has closed.</summary>
        public async Task<Tachyon.Core.PlayerUi.UpdatePollAnswer> PlayerUpdateVoteAsync(string choice, CancellationToken ct = default(CancellationToken))
        {
            try { return await PlaybackSendAsync<Tachyon.Core.PlayerUi.UpdatePollAnswer>(HttpMethod.Post, "/update/vote", new { choice }, QuickTimeout, ct).ConfigureAwait(false); }
            catch (Exception) when (!ct.IsCancellationRequested) { return null; }
        }

        /// <summary>
        /// GET /health: up, slow (no answer within 10 seconds: a busy server) or down (the connection is refused, or a
        /// proxy answers 502/503/504: a restart). A refusal has to repeat after <paramref name="gap"/> (1.5 s) before it counts.
        /// </summary>
        public async Task<ServerState> PlayerServerStateAsync(CancellationToken ct = default(CancellationToken), TimeSpan? gap = null)
        {
            var first = await ProbeServerAsync(ct).ConfigureAwait(false);
            if (first != ServerState.Down) return first;
            await Task.Delay(gap ?? TimeSpan.FromMilliseconds(1500), ct).ConfigureAwait(false);
            return await ProbeServerAsync(ct).ConfigureAwait(false);
        }

        async Task<ServerState> ProbeServerAsync(CancellationToken ct)
        {
            try
            {
                await PlaybackSendRawAsync(HttpMethod.Get, "/health", null, PlayerHealthTimeout, ct).ConfigureAwait(false);
                return ServerState.Up;
            }
            catch (Exception e) when (!ct.IsCancellationRequested) { return ServerProbe.Classify(e); }
        }
    }
}
