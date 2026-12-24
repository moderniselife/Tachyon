using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core.Playback;

namespace Tachyon.Core
{
    // Live TV calls (Android's ApiClient.kt "Live TV and DVR"; crates/api/src/livetv.rs, mounted under /livetv).
    public partial class ApiClient
    {
        /// <summary>How many channels one page asks for (a server can have 20,000).</summary>
        public const int LiveChannelPage = 60;

        // Live sessions are stopped on their own route and have no progress to save, so the playback calls
        // (ApiClient.Playback.cs) look here to tell the two kinds apart by session id.
        readonly ConcurrentDictionary<string, bool> liveSessions = new ConcurrentDictionary<string, bool>();

        internal bool IsLiveSession(string sessionId) => !string.IsNullOrEmpty(sessionId) && liveSessions.ContainsKey(sessionId);

        /// <summary>GET /livetv/status: whether Live TV is set up and what it can do.</summary>
        public async Task<LiveStatus> LiveStatusAsync(CancellationToken ct = default(CancellationToken))
            => await GetAsync<LiveStatus>("/livetv/status", ct: ct).ConfigureAwait(false) ?? new LiveStatus();

        /// <summary>
        /// GET /livetv/channels: a page of channels matching <paramref name="q"/> (name or number) in a network.
        /// With <paramref name="around"/> the page has that channel in the middle (for flicking up and down) and the offset is ignored.
        /// </summary>
        public async Task<ChannelList> LiveChannelsAsync(string q = null, string network = null, int offset = 0, int limit = LiveChannelPage,
            bool nowNext = true, string around = null, CancellationToken ct = default(CancellationToken))
        {
            var query = Query(
                "nowNext", nowNext ? "true" : "false",
                "q", string.IsNullOrWhiteSpace(q) ? null : q.Trim(),
                "network", network,
                "offset", around == null ? offset.ToString(CultureInfo.InvariantCulture) : null,
                "limit", limit.ToString(CultureInfo.InvariantCulture),
                "around", around);
            return await GetAsync<ChannelList>("/livetv/channels", query, ct: ct).ConfigureAwait(false) ?? new ChannelList();
        }

        /// <summary>How many channels a network's shelf on the Networks page holds.</summary>
        public const int LiveNetworkPreview = 12;

        /// <summary>
        /// GET /livetv/networks. An older server without them gives an empty list. With <paramref name="preview"/> each network
        /// carries that many of its channels (with what is on now and next) for a shelf.
        /// </summary>
        public async Task<List<LiveNetwork>> LiveNetworksAsync(int preview = 0, CancellationToken ct = default(CancellationToken))
        {
            try
            {
                var query = preview > 0 ? Query("preview", preview.ToString(CultureInfo.InvariantCulture)) : null;
                return (await GetAsync<LiveNetworkList>("/livetv/networks", query, ct: ct).ConfigureAwait(false))?.Items ?? new List<LiveNetwork>();
            }
            catch (ApiException) { return new List<LiveNetwork>(); }
        }

        /// <summary>GET /livetv/networks/{id}: the network and a page of its channels, narrowed to a category or words in the name.</summary>
        public async Task<LiveNetworkDetail> LiveNetworkAsync(string id, string category = null, string q = null, int offset = 0, int limit = LiveChannelPage,
            CancellationToken ct = default(CancellationToken))
        {
            var query = Query(
                "category", string.IsNullOrWhiteSpace(category) ? null : category,
                "q", string.IsNullOrWhiteSpace(q) ? null : q.Trim(),
                "offset", offset.ToString(CultureInfo.InvariantCulture),
                "limit", limit.ToString(CultureInfo.InvariantCulture));
            return await GetAsync<LiveNetworkDetail>("/livetv/networks/" + Uri.EscapeDataString(id ?? ""), query, ct: ct).ConfigureAwait(false) ?? new LiveNetworkDetail();
        }

        /// <summary>POST /livetv/recordings: records a programme from the guide.</summary>
        public Task ScheduleRecordingAsync(string programmeId, CancellationToken ct = default(CancellationToken)) =>
            PostUnitAsync("/livetv/recordings", new { programmeId }, ct);

        /// <summary>GET /livetv/guide: what is on in [start, end) on these channels.</summary>
        public async Task<Guide> LiveGuideAsync(DateTimeOffset start, DateTimeOffset end, IEnumerable<string> channelIds = null,
            CancellationToken ct = default(CancellationToken))
        {
            var ids = channelIds == null ? null : string.Join(",", channelIds);
            var query = Query("start", LiveTime.Format(start.ToUnixTimeMilliseconds()), "end", LiveTime.Format(end.ToUnixTimeMilliseconds()), "channelIds", ids);
            return await GetAsync<Guide>("/livetv/guide", query, ct: ct).ConfigureAwait(false) ?? new Guide();
        }

        /// <summary>PUT or DELETE /livetv/channels/{id}/favourite.</summary>
        public Task SetChannelFavouriteAsync(string channelId, bool on, CancellationToken ct = default(CancellationToken))
        {
            var path = "/livetv/channels/" + Uri.EscapeDataString(channelId ?? "") + "/favourite";
            return on ? PutUnitAsync(path, null, ct) : DeleteAsync(path, ct);
        }

        /// <summary>
        /// POST /livetv/channels/{id}/play: tunes in and opens a live session (a free tuner is taken until it is stopped).
        /// The answer is shaped like a title's play session so the player's own code opens it; its Title is the channel.
        /// </summary>
        public async Task<PlaySession> LivePlayAsync(string channelId, DeviceProfile profile, CancellationToken ct = default(CancellationToken))
        {
            var answer = await PlaybackSendAsync<LivePlayAnswer>(HttpMethod.Post, "/livetv/channels/" + Uri.EscapeDataString(channelId ?? "") + "/play",
                new PlayRequest { Profile = profile }, PlayTimeout, ct).ConfigureAwait(false);
            if (answer == null || string.IsNullOrEmpty(answer.Id)) throw new PlaybackApiException(502, "bad_answer", "The server did not start this channel.");
            liveSessions[answer.Id] = true;
            return LiveLogic.ToSession(answer);
        }

        /// <summary>POST /livetv/sessions/{id}/stop: gives the tuner back. Quiet about a session that is already gone.</summary>
        internal async Task LiveStopAsync(string sessionId, CancellationToken ct = default(CancellationToken))
        {
            if (string.IsNullOrEmpty(sessionId)) return;
            bool ignored;
            liveSessions.TryRemove(sessionId, out ignored);
            await PlaybackSendRawAsync(HttpMethod.Post, "/livetv/sessions/" + Uri.EscapeDataString(sessionId) + "/stop", null, QuickTimeout, ct).ConfigureAwait(false);
        }
    }
}
