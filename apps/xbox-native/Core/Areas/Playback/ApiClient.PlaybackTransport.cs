// Playback area: how this area's calls reach the server.
//
// The default transport sends through the base client's own HttpClient and sign-in (token and profile
// come from the session on every call), so there is one place for auth and nothing to set after
// sign-in or a profile switch. Assign PlaybackTransport only to replace the network (tests).
using System;
using System.Net;
using System.Net.Http;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json;
using Newtonsoft.Json.Linq;

namespace Tachyon.Core
{
    /// <summary>Sends one request to the server and returns the response body (throws PlaybackApiException when it is not a success).</summary>
    public interface IPlaybackTransport
    {
        Task<string> SendAsync(HttpMethod method, string url, string jsonBody, TimeSpan timeout, CancellationToken ct);
    }

    /// <summary>A server answer that was not a success, with the plain-language message the server gave.</summary>
    public class PlaybackApiException : Exception
    {
        public PlaybackApiException(int status, string code, string message) : base(message)
        {
            Status = status;
            Code = code ?? "";
        }

        public int Status { get; }
        public string Code { get; }

        /// <summary>Reads `{"error":{"code","message"}}`; falls back to the HTTP status.</summary>
        public static PlaybackApiException From(int status, string reason, string body)
        {
            string code = "http_" + status, message = null;
            try
            {
                var err = JObject.Parse(body ?? "")["error"] as JObject;
                if (err != null)
                {
                    code = (string)err["code"] ?? code;
                    message = (string)err["message"];
                }
            }
            catch (Exception) { /* not JSON: use the reason */ }
            // a blank message is the server's way of saying "no words of my own": use the shared sentence for the code, not the HTTP reason ("Gone")
            if (string.IsNullOrWhiteSpace(message)) message = Tachyon.Core.Playback.PlaybackErrors.Message(code, null);
            if (string.IsNullOrWhiteSpace(message)) message = string.IsNullOrWhiteSpace(reason) ? "The server could not do that." : reason;
            return new PlaybackApiException(status, code, message);
        }
    }

    /// <summary>The default: playback calls go through the base client's own HttpClient and sign-in, so there is one place for auth.</summary>
    internal sealed class DefaultPlaybackTransport : IPlaybackTransport
    {
        readonly ApiClient _api;

        public DefaultPlaybackTransport(ApiClient api) { _api = api; }

        public Task<string> SendAsync(HttpMethod method, string url, string jsonBody, TimeSpan timeout, CancellationToken ct)
            => _api.PlaybackHttpAsync(method, url, jsonBody, timeout, ct);
    }

    public partial class ApiClient
    {
        IPlaybackTransport _playbackTransport;
        string _playbackToken, _playbackProfileId;

        /// <summary>
        /// The signed-in token the playback calls send (Bearer); it also goes on media addresses as ?token=.
        /// It follows the app's sign-in on its own: leave it alone and it is whatever the session holds now.
        /// Setting it overrides that (tests, tools); null goes back to following the session.
        /// </summary>
        public string PlaybackToken
        {
            get { return _playbackToken ?? conn().Token; }
            set { _playbackToken = value; }
        }

        /// <summary>The profile the requests act for (header X-Tachyon-Profile). Follows the session's profile unless set.</summary>
        public string PlaybackProfileId
        {
            get { return _playbackProfileId ?? conn().ProfileId; }
            set { _playbackProfileId = value; }
        }

        /// <summary>Replace to send playback calls through some other pipeline (tests use a fake).</summary>
        public IPlaybackTransport PlaybackTransport
        {
            get { return _playbackTransport ?? (_playbackTransport = new DefaultPlaybackTransport(this)); }
            set { _playbackTransport = value; }
        }

        /// <summary>One playback request on the base client's HttpClient with its auth. A 401 ends the session like any other call.</summary>
        internal async Task<string> PlaybackHttpAsync(HttpMethod method, string url, string jsonBody, TimeSpan timeout, CancellationToken ct)
        {
            using (var cts = CancellationTokenSource.CreateLinkedTokenSource(ct))
            {
                cts.CancelAfter(timeout);
                using (var req = new HttpRequestMessage(method, url))
                {
                    var token = PlaybackToken;
                    var profile = PlaybackProfileId;
                    // Only the person's own server gets the token and profile (a subtitle address can name another host).
                    var own = Tachyon.Core.Playback.MediaUrls.IsOwnServer(url, BaseUrl);
                    if (own && !string.IsNullOrEmpty(token)) req.Headers.TryAddWithoutValidation("Authorization", "Bearer " + token);
                    if (own && !string.IsNullOrEmpty(profile)) req.Headers.TryAddWithoutValidation("X-Tachyon-Profile", profile);
                    // these calls start the session, so this is the name Now Playing and the history show
                    req.Headers.TryAddWithoutValidation("X-Tachyon-Client", ClientName);
                    req.Headers.TryAddWithoutValidation("X-Tachyon-Tz-Offset", TzOffsetMinutes().ToString(System.Globalization.CultureInfo.InvariantCulture));
                    req.Headers.TryAddWithoutValidation("Accept", "application/json");
                    if (method != HttpMethod.Get && method != HttpMethod.Delete)
                        req.Content = new StringContent(string.IsNullOrEmpty(jsonBody) ? "{}" : jsonBody, Encoding.UTF8, "application/json");
                    string text;
                    HttpStatusCode status;
                    string reason;
                    try
                    {
                        using (var resp = await http.SendAsync(req, cts.Token).ConfigureAwait(false))
                        {
                            text = await resp.Content.ReadAsStringAsync().ConfigureAwait(false);
                            status = resp.StatusCode;
                            reason = resp.ReasonPhrase;
                        }
                    }
                    catch (OperationCanceledException) when (!ct.IsCancellationRequested)
                    {
                        throw new TimeoutException("The server took too long to answer.");
                    }
                    if ((int)status < 200 || (int)status > 299)
                    {
                        if (status == HttpStatusCode.Unauthorized) Unauthorized?.Invoke();
                        throw PlaybackApiException.From((int)status, reason, text);
                    }
                    return text;
                }
            }
        }

        internal static readonly JsonSerializerSettings PlaybackJson = new JsonSerializerSettings
        {
            ContractResolver = new Newtonsoft.Json.Serialization.CamelCasePropertyNamesContractResolver(),
            NullValueHandling = NullValueHandling.Ignore,
            MissingMemberHandling = MissingMemberHandling.Ignore,
        };

        internal static readonly TimeSpan QuickTimeout = TimeSpan.FromSeconds(20);

        internal async Task<T> PlaybackSendAsync<T>(HttpMethod method, string path, object body, TimeSpan timeout, CancellationToken ct)
        {
            var text = await PlaybackSendRawAsync(method, path, body, timeout, ct).ConfigureAwait(false);
            if (string.IsNullOrWhiteSpace(text) || text.Trim() == "null") return default(T);
            return JsonConvert.DeserializeObject<T>(text, PlaybackJson);
        }

        internal Task<string> PlaybackSendRawAsync(HttpMethod method, string path, object body, TimeSpan timeout, CancellationToken ct)
        {
            var json = body == null ? null : JsonConvert.SerializeObject(body, PlaybackJson);
            return PlaybackTransport.SendAsync(method, Url(path), json, timeout, ct);
        }
    }
}
