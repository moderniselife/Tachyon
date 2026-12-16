// Playback area: how this area's calls reach the server.
//
// ASSUMPTIONS about the base ApiClient (Core/ApiClient.cs), kept to the minimum so the base can be
// replaced freely: only `Url(path)` is used. Everything else lives here. When the base ApiClient has
// its own authenticated HTTP pipeline, wire it in with ONE line, for example in its constructor:
//
//     PlaybackTransport = new MyAuthedTransport(...);   // implements IPlaybackTransport
//
// or simply set PlaybackToken / PlaybackProfileId after sign-in and keep the default transport.
using System;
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
            if (string.IsNullOrWhiteSpace(message)) message = string.IsNullOrWhiteSpace(reason) ? "The server could not do that." : reason;
            return new PlaybackApiException(status, code, message);
        }
    }

    internal sealed class DefaultPlaybackTransport : IPlaybackTransport
    {
        static readonly HttpClient Client = new HttpClient { Timeout = System.Threading.Timeout.InfiniteTimeSpan };
        readonly ApiClient _api;

        public DefaultPlaybackTransport(ApiClient api) { _api = api; }

        public async Task<string> SendAsync(HttpMethod method, string url, string jsonBody, TimeSpan timeout, CancellationToken ct)
        {
            using (var cts = CancellationTokenSource.CreateLinkedTokenSource(ct))
            {
                cts.CancelAfter(timeout);
                using (var req = new HttpRequestMessage(method, url))
                {
                    if (!string.IsNullOrEmpty(_api.PlaybackToken)) req.Headers.TryAddWithoutValidation("Authorization", "Bearer " + _api.PlaybackToken);
                    if (!string.IsNullOrEmpty(_api.PlaybackProfileId)) req.Headers.TryAddWithoutValidation("X-Tachyon-Profile", _api.PlaybackProfileId);
                    req.Headers.TryAddWithoutValidation("Accept", "application/json");
                    if (method != HttpMethod.Get && method != HttpMethod.Delete)
                        req.Content = new StringContent(string.IsNullOrEmpty(jsonBody) ? "{}" : jsonBody, Encoding.UTF8, "application/json");
                    using (var resp = await Client.SendAsync(req, cts.Token).ConfigureAwait(false))
                    {
                        var text = await resp.Content.ReadAsStringAsync().ConfigureAwait(false);
                        if (!resp.IsSuccessStatusCode) throw PlaybackApiException.From((int)resp.StatusCode, resp.ReasonPhrase, text);
                        return text;
                    }
                }
            }
        }
    }

    public partial class ApiClient
    {
        IPlaybackTransport _playbackTransport;

        /// <summary>Signed-in token (Bearer) used by the default playback transport; also goes on media addresses as ?token=.</summary>
        public string PlaybackToken { get; set; }

        /// <summary>The profile the requests act for (header X-Tachyon-Profile), when one is chosen.</summary>
        public string PlaybackProfileId { get; set; }

        /// <summary>Replace to send playback calls through the app's own authenticated pipeline.</summary>
        public IPlaybackTransport PlaybackTransport
        {
            get { return _playbackTransport ?? (_playbackTransport = new DefaultPlaybackTransport(this)); }
            set { _playbackTransport = value; }
        }

        internal static readonly JsonSerializerSettings PlaybackJson = new JsonSerializerSettings
        {
            ContractResolver = new Newtonsoft.Json.Serialization.CamelCasePropertyNamesContractResolver(),
            NullValueHandling = NullValueHandling.Ignore,
            MissingMemberHandling = MissingMemberHandling.Ignore,
        };

        internal static readonly TimeSpan PlayTimeout = TimeSpan.FromSeconds(120);   // the server opens the file first, which can be slow on a remote source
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
