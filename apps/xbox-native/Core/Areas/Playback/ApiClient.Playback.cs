// Playback endpoints. Base-class assumption: only the playback transport in
// ApiClient.PlaybackTransport.cs (see the note there).
// Ported from apps/android .../data/ApiClient.kt and apps/apple TachyonClient playback calls.
using System;
using System.Collections.Generic;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    using Tachyon.Core.Playback;

    public partial class ApiClient
    {
        /// <summary>POST /titles/{id}/play: opens a session. Audio and subtitle indexes are the server's track indexes.</summary>
        public Task<PlaySession> PlayAsync(string titleId, DeviceProfile profile, int? audioIndex = null, int? subtitleIndex = null,
            long? startMs = null, string fileId = null, string quality = null, string qualityReason = null, CancellationToken ct = default(CancellationToken))
        {
            var body = new PlayRequest { Profile = profile, AudioIndex = audioIndex, SubtitleIndex = subtitleIndex, StartMs = startMs, FileId = fileId, Quality = quality, QualityReason = qualityReason };
            return PlaybackSendAsync<PlaySession>(HttpMethod.Post, "/titles/" + Uri.EscapeDataString(titleId) + "/play", body, PlayTimeout, ct);
        }

        /// <summary>POST /sessions/{id}/quality: the stalls so far (running totals), the player's own line estimate and its buffer; the answer says whether to keep the quality, step down or offer the way back.</summary>
        public Task<QualityAdvice> SessionQualityAsync(string sessionId, QualityReport report, CancellationToken ct = default(CancellationToken)) =>
            PlaybackSendAsync<QualityAdvice>(HttpMethod.Post, "/sessions/" + Uri.EscapeDataString(sessionId) + "/quality", report, QuickTimeout, ct);

        /// <summary>GET /sessions/{id}/start: which step the start of a play is at; null from an older server or for a gone session (the plain spinner stays).</summary>
        public async Task<StartStage> StartStageAsync(string sessionId, CancellationToken ct = default(CancellationToken))
        {
            try { return await PlaybackSendAsync<StartStage>(HttpMethod.Get, "/sessions/" + Uri.EscapeDataString(sessionId) + "/start", null, QuickTimeout, ct).ConfigureAwait(false); }
            catch (Exception) { return null; }
        }

        /// <summary>POST /sessions/{id}/progress: where the picture is (sent every few seconds and on pause).</summary>
        public Task PlaybackProgressAsync(string sessionId, long positionMs, bool paused, CancellationToken ct = default(CancellationToken)) =>
            IsLiveSession(sessionId) ? Task.CompletedTask : // a live channel has no place to save (Core/Areas/LiveTv)
            PlaybackSendRawAsync(HttpMethod.Post, "/sessions/" + Uri.EscapeDataString(sessionId) + "/progress", new ProgressBody { PositionMs = Math.Max(0, positionMs), Paused = paused }, QuickTimeout, ct);

        /// <summary>POST /sessions/{id}/stop: ends the session and saves the position.</summary>
        public Task PlaybackStopAsync(string sessionId, long positionMs, CancellationToken ct = default(CancellationToken)) =>
            IsLiveSession(sessionId) ? LiveStopAsync(sessionId, ct) : // a live session gives its tuner back on its own route
            PlaybackSendRawAsync(HttpMethod.Post, "/sessions/" + Uri.EscapeDataString(sessionId) + "/stop", new StopBody { PositionMs = Math.Max(0, positionMs) }, QuickTimeout, ct);

        /// <summary>GET /titles/{id}/next: resume or next unwatched episode, or null.</summary>
        public Task<PlayItem> NextEpisodeAsync(string titleId, CancellationToken ct = default(CancellationToken)) =>
            PlaybackSendAsync<PlayItem>(HttpMethod.Get, "/titles/" + Uri.EscapeDataString(titleId) + "/next", null, QuickTimeout, ct);

        /// <summary>GET /titles/{id}/trickplay: scrub thumbnails, or null (404) until generated.</summary>
        public async Task<TrickplayManifest> TrickplayAsync(string titleId, CancellationToken ct = default(CancellationToken))
        {
            try { return await PlaybackSendAsync<TrickplayManifest>(HttpMethod.Get, "/titles/" + Uri.EscapeDataString(titleId) + "/trickplay", null, QuickTimeout, ct).ConfigureAwait(false); }
            catch (PlaybackApiException e) when (e.Status == 404) { return null; }
        }

        // ---- subtitles from OpenSubtitles ----

        /// <summary>GET /subtitles/status: whether the server has OpenSubtitles set up.</summary>
        public async Task<bool> SubtitleSearchEnabledAsync(CancellationToken ct = default(CancellationToken))
        {
            var r = await PlaybackSendAsync<Newtonsoft.Json.Linq.JObject>(HttpMethod.Get, "/subtitles/status", null, QuickTimeout, ct).ConfigureAwait(false);
            return r != null && (bool?)r["enabled"] == true;
        }

        /// <summary>GET /titles/{id}/subtitles/search?lang=en,fr (404 when not set up gives an empty list).</summary>
        public async Task<List<SubtitleHit>> SearchSubtitlesAsync(string titleId, string lang, CancellationToken ct = default(CancellationToken))
        {
            try
            {
                var r = await PlaybackSendAsync<SubtitleHits>(HttpMethod.Get, "/titles/" + Uri.EscapeDataString(titleId) + "/subtitles/search?lang=" + Uri.EscapeDataString(lang ?? "en"), null, QuickTimeout, ct).ConfigureAwait(false);
                return r?.Items ?? new List<SubtitleHit>();
            }
            catch (PlaybackApiException e) when (e.Status == 404) { return new List<SubtitleHit>(); }
        }

        /// <summary>POST /titles/{id}/subtitles/download. Start a new play session afterwards to see the track.</summary>
        public Task<SubtitleDownloadResult> DownloadSubtitleAsync(string titleId, long osFileId, string language, string fileId = null, string label = null, CancellationToken ct = default(CancellationToken)) =>
            PlaybackSendAsync<SubtitleDownloadResult>(HttpMethod.Post, "/titles/" + Uri.EscapeDataString(titleId) + "/subtitles/download",
                new SubtitleDownloadBody { OsFileId = osFileId, Language = language, FileId = fileId, Label = label }, QuickTimeout, ct);

        /// <summary>Downloads a text file (a WebVTT subtitle) with the signed-in token.</summary>
        public Task<string> PlaybackGetTextAsync(string absoluteUrl, CancellationToken ct = default(CancellationToken)) =>
            PlaybackTransport.SendAsync(HttpMethod.Get, absoluteUrl, null, QuickTimeout, ct);

        // ---- play queues ----

        public Task<PlayQueue> CreateQueueAsync(QueueRequest req, CancellationToken ct = default(CancellationToken)) =>
            PlaybackSendAsync<PlayQueue>(HttpMethod.Post, "/queues", req, QuickTimeout, ct);

        public Task<PlayQueue> QueueAsync(string id, CancellationToken ct = default(CancellationToken)) =>
            PlaybackSendAsync<PlayQueue>(HttpMethod.Get, "/queues/" + Uri.EscapeDataString(id), null, QuickTimeout, ct);

        /// <summary>Moves on and returns the entry to play (Item is null past the end).</summary>
        public Task<QueueStep> QueueNextAsync(string id, CancellationToken ct = default(CancellationToken)) =>
            PlaybackSendAsync<QueueStep>(HttpMethod.Post, "/queues/" + Uri.EscapeDataString(id) + "/next", null, QuickTimeout, ct);

        public Task<QueueStep> QueuePreviousAsync(string id, CancellationToken ct = default(CancellationToken)) =>
            PlaybackSendAsync<QueueStep>(HttpMethod.Post, "/queues/" + Uri.EscapeDataString(id) + "/previous", null, QuickTimeout, ct);
    }
}
