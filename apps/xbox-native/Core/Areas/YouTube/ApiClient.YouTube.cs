using System;
using System.Globalization;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;

namespace Tachyon.Core
{
    // YouTube through Tachyon (Android's ApiClient.kt, "// YouTube"): the server finds videos with yt-dlp and plays them as HLS.
    public partial class ApiClient
    {
        public async Task<YouTubeStatus> YouTubeStatusAsync(CancellationToken ct = default(CancellationToken))
            => await GetAsync<YouTubeStatus>("/youtube/status", ct: ct).ConfigureAwait(false) ?? new YouTubeStatus();

        public async Task<YouTubeHome> YouTubeHomeAsync(CancellationToken ct = default(CancellationToken))
            => await GetAsync<YouTubeHome>("/youtube/home", ct: ct).ConfigureAwait(false) ?? new YouTubeHome();

        /// <summary>The account's Subscriptions, Watch later, Liked or History.</summary>
        public async Task<System.Collections.Generic.List<YouTubeItem>> YouTubeFeedAsync(YouTubeFeed feed, CancellationToken ct = default(CancellationToken))
        {
            var r = await GetAsync<YouTubeList>("/youtube/feed/" + feed.Path, Query("limit", "60"), ct: ct).ConfigureAwait(false);
            return r?.Items ?? new System.Collections.Generic.List<YouTubeItem>();
        }

        public async Task<System.Collections.Generic.List<YouTubeItem>> YouTubeSearchAsync(string q, CancellationToken ct = default(CancellationToken))
        {
            var r = await GetAsync<YouTubeList>("/youtube/search", Query("q", q, "limit", "40"), ct: ct).ConfigureAwait(false);
            return r?.Items ?? new System.Collections.Generic.List<YouTubeItem>();
        }

        public async Task<YouTubeChannelPage> YouTubeChannelAsync(string id, CancellationToken ct = default(CancellationToken))
            => await GetAsync<YouTubeChannelPage>("/youtube/channel/" + Uri.EscapeDataString(id ?? ""), Query("limit", "60"), ct: ct).ConfigureAwait(false)
               ?? new YouTubeChannelPage();

        /// <summary>POST /youtube/videos/{id}/play. restart starts over; startS carries on from a place (after a server restart).</summary>
        public async Task<YouTubePlay> YouTubePlayAsync(string id, bool restart = false, double? startS = null, int? maxHeight = null, CancellationToken ct = default(CancellationToken))
        {
            var body = new JObject { ["restart"] = restart };
            if (startS.HasValue && startS.Value > 0) body["startS"] = startS.Value;
            if (maxHeight.HasValue) body["maxHeight"] = maxHeight.Value;
            // the server runs yt-dlp first, which can take a while: wait as long as a film that opens slowly
            var text = await SendAsync(HttpMethod.Post, "/youtube/videos/" + Uri.EscapeDataString(id ?? "") + "/play", null, BodyText(body), null, PlayTimeout, ct).ConfigureAwait(false);
            return Decode<YouTubePlay>(text);
        }

        /// <summary>POST /youtube/videos/{id}/progress: where the video is, so it can be carried on and shown as watched.</summary>
        public Task YouTubeProgressAsync(string id, double positionS, double? durationS, CancellationToken ct = default(CancellationToken))
        {
            var body = new JObject { ["positionS"] = positionS };
            if (durationS.HasValue) body["durationS"] = durationS.Value;
            return PostUnitAsync("/youtube/videos/" + Uri.EscapeDataString(id ?? "") + "/progress", body, ct);
        }

        /// <summary>POST /youtube/sessions/{id}/stop: gives the stream back.</summary>
        public Task YouTubeStopAsync(string sessionId, CancellationToken ct = default(CancellationToken))
            => PostUnitAsync("/youtube/sessions/" + Uri.EscapeDataString(sessionId ?? "") + "/stop", null, ct);
    }
}
