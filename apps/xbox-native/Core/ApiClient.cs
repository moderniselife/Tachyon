using System;
using System.Collections.Generic;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;

namespace Tachyon.Core
{
    /// <summary>What the HTTP layer needs to know about the signed-in session.</summary>
    public sealed class Conn
    {
        public Conn(string baseUrl, string token = null, string profileId = null)
        {
            BaseUrl = baseUrl ?? "";
            Token = token;
            ProfileId = profileId;
        }

        public string BaseUrl { get; }
        public string Token { get; }
        public string ProfileId { get; }
    }

    /// <summary>
    /// Talks to a Tachyon server (/api/v1). This part holds what every area shares: addresses, the bearer
    /// token and profile headers, timeouts, error decoding and the sign-out on 401. Each area adds its calls in
    /// a file of its own, Core/Areas/&lt;Area&gt;/ApiClient.&lt;Area&gt;.cs, as more of this partial class, using
    /// GetAsync, PostAsync, PostUnitAsync, PutAsync, PutUnitAsync and DeleteAsync. Method names end in Async.
    /// </summary>
    public partial class ApiClient
    {
        /// <summary>Starting playback waits for the server to open the file, which can take a while on a slow remote source.</summary>
        public static readonly TimeSpan DefaultPlayTimeout = TimeSpan.FromSeconds(120);

        readonly Func<Conn> conn;
        readonly HttpClient http;

        /// <summary>A client for one fixed server, with no sign-in (used by the first tests and the connect screen).</summary>
        public ApiClient(string baseUrl)
            : this(MakeConn(baseUrl))
        {
        }

        /// <param name="conn">The current server, token and profile; asked for on every request so sign-in changes apply at once.</param>
        /// <param name="handler">Replaces the network (tests); null uses the platform's.</param>
        public ApiClient(Func<Conn> conn, HttpMessageHandler handler = null)
        {
            this.conn = conn ?? throw new ArgumentNullException(nameof(conn));
            http = handler == null ? new HttpClient() : new HttpClient(handler, false);
            // timeouts are applied per request (a play call waits longer than a page of titles)
            http.Timeout = System.Threading.Timeout.InfiniteTimeSpan;
        }

        static Func<Conn> MakeConn(string baseUrl)
        {
            if (string.IsNullOrWhiteSpace(baseUrl)) throw new ArgumentException("A server address is needed.", nameof(baseUrl));
            var c = new Conn(baseUrl.TrimEnd('/'));
            return () => c;
        }

        /// <summary>Raised when a signed-in request is refused with 401: the session ended, so the app signs out.
        /// Not raised for /auth/ calls, where 401 just means a wrong password. May arrive on any thread.</summary>
        public event Action Unauthorized;

        public TimeSpan RequestTimeout { get; set; } = TimeSpan.FromSeconds(30);
        public TimeSpan PlayTimeout { get; set; } = DefaultPlayTimeout;

        /// <summary>What the server calls this device: sent as X-Tachyon-Client with every call, playback ones too.</summary>
        internal const string ClientName = "Xbox";

        /// <summary>Minutes east of UTC, sent as X-Tachyon-Tz-Offset so recommendations know the time of day here.</summary>
        public Func<int> TzOffsetMinutes { get; set; } = () => (int)TimeZoneInfo.Local.GetUtcOffset(DateTime.UtcNow).TotalMinutes;

        /// <summary>The server's address without a trailing slash.</summary>
        public string BaseUrl => conn().BaseUrl.TrimEnd('/');

        /// <summary>The full address of an API route, e.g. Url("/titles") for "{server}/api/v1/titles".</summary>
        public string Url(string path) => BaseUrl + "/api/v1/" + path.TrimStart('/');

        // ---- what areas build on ----

        internal async Task<T> GetAsync<T>(string path, IEnumerable<KeyValuePair<string, string>> query = null,
            string baseOverride = null, TimeSpan? timeout = null, CancellationToken ct = default(CancellationToken))
        {
            var text = await SendAsync(HttpMethod.Get, path, query, null, baseOverride, timeout, ct).ConfigureAwait(false);
            return Decode<T>(text);
        }

        /// <summary>body: a model (written as JSON, nulls left out), a JObject, or a string that already is JSON.</summary>
        internal async Task<T> PostAsync<T>(string path, object body = null, CancellationToken ct = default(CancellationToken), string baseOverride = null)
        {
            var text = await SendAsync(HttpMethod.Post, path, null, BodyText(body), baseOverride, null, ct).ConfigureAwait(false);
            return Decode<T>(text);
        }

        internal Task PostUnitAsync(string path, object body = null, CancellationToken ct = default(CancellationToken))
            => SendAsync(HttpMethod.Post, path, null, BodyText(body), null, null, ct);

        internal async Task<T> PutAsync<T>(string path, object body = null, CancellationToken ct = default(CancellationToken))
        {
            var text = await SendAsync(HttpMethod.Put, path, null, BodyText(body), null, null, ct).ConfigureAwait(false);
            return Decode<T>(text);
        }

        internal Task PutUnitAsync(string path, object body = null, CancellationToken ct = default(CancellationToken))
            => SendAsync(HttpMethod.Put, path, null, BodyText(body), null, null, ct);

        internal static readonly HttpMethod PatchMethod = new HttpMethod("PATCH");

        internal async Task<T> PatchAsync<T>(string path, object body = null, CancellationToken ct = default(CancellationToken))
        {
            var text = await SendAsync(PatchMethod, path, null, BodyText(body), null, null, ct).ConfigureAwait(false);
            return Decode<T>(text);
        }

        internal Task DeleteAsync(string path, CancellationToken ct = default(CancellationToken))
            => SendAsync(HttpMethod.Delete, path, null, null, null, null, ct);

        /// <summary>Query helper: pairs with a null or empty value are left out.</summary>
        internal static List<KeyValuePair<string, string>> Query(params string[] keyValues)
        {
            var list = new List<KeyValuePair<string, string>>();
            for (var i = 0; i + 1 < keyValues.Length; i += 2) list.Add(new KeyValuePair<string, string>(keyValues[i], keyValues[i + 1]));
            return list;
        }

        internal static string BodyText(object body)
        {
            if (body == null) return "{}";
            if (body is string s) return s;
            if (body is JToken t) return t.ToString(Newtonsoft.Json.Formatting.None);
            return TachyonJson.Serialize(body);
        }

        static T Decode<T>(string text)
        {
            if (string.IsNullOrWhiteSpace(text)) return default(T);
            return TachyonJson.Deserialize<T>(text);
        }

        static string QueryString(IEnumerable<KeyValuePair<string, string>> query)
        {
            if (query == null) return "";
            var sb = new StringBuilder();
            foreach (var kv in query)
            {
                if (string.IsNullOrEmpty(kv.Value)) continue;
                sb.Append(sb.Length == 0 ? '?' : '&').Append(Uri.EscapeDataString(kv.Key)).Append('=').Append(Uri.EscapeDataString(kv.Value));
            }
            return sb.ToString();
        }

        async Task<string> SendAsync(HttpMethod method, string path, IEnumerable<KeyValuePair<string, string>> query,
            string body, string baseOverride, TimeSpan? timeout, CancellationToken ct)
        {
            var c = conn();
            var server = (baseOverride ?? c.BaseUrl ?? "").TrimEnd('/');
            if (server.Length == 0) throw new InvalidOperationException("No server address is set.");
            var url = server + "/api/v1" + path + QueryString(query);

            using (var req = new HttpRequestMessage(method, url))
            {
                // a request to another server (an address being tried, an invite) carries none of this server's sign-in
                var own = baseOverride == null;
                if (own && !string.IsNullOrEmpty(c.Token)) req.Headers.Authorization = new AuthenticationHeaderValue("Bearer", c.Token);
                if (own && !string.IsNullOrEmpty(c.ProfileId)) req.Headers.TryAddWithoutValidation("X-Tachyon-Profile", c.ProfileId);
                // what the server calls this device (a phone asked to sign it in sees "Xbox", not nothing)
                req.Headers.TryAddWithoutValidation("X-Tachyon-Client", ClientName);
                req.Headers.TryAddWithoutValidation("X-Tachyon-Tz-Offset", TzOffsetMinutes().ToString(System.Globalization.CultureInfo.InvariantCulture));
                req.Headers.Accept.Add(new MediaTypeWithQualityHeaderValue("application/json"));
                if (method == HttpMethod.Post || method == HttpMethod.Put || method == PatchMethod)
                    req.Content = new StringContent(body ?? "{}", Encoding.UTF8, "application/json");

                var limit = timeout ?? (path.EndsWith("/play", StringComparison.Ordinal) ? PlayTimeout : RequestTimeout);
                string text;
                int status;
                bool ok;
                using (var cts = CancellationTokenSource.CreateLinkedTokenSource(ct))
                {
                    cts.CancelAfter(limit);
                    try
                    {
                        using (var resp = await http.SendAsync(req, cts.Token).ConfigureAwait(false))
                        {
                            text = await resp.Content.ReadAsStringAsync().ConfigureAwait(false);
                            status = (int)resp.StatusCode;
                            ok = resp.IsSuccessStatusCode;
                        }
                    }
                    catch (OperationCanceledException) when (!ct.IsCancellationRequested)
                    {
                        throw new TimeoutException("The server took too long to answer.");
                    }
                }

                if (!ok)
                {
                    if (status == 401 && !path.StartsWith("/auth/", StringComparison.Ordinal)) Unauthorized?.Invoke();
                    throw ErrorFrom(status, text);
                }
                return text;
            }
        }

        static ApiException ErrorFrom(int status, string text)
        {
            string code = null, message = null;
            var choices = new List<string>();
            try
            {
                var err = JObject.Parse(text)["error"] as JObject;
                if (err != null)
                {
                    code = (string)err["code"];
                    message = (string)err["message"];
                    if (err["data"] is JObject data && data["profiles"] is JArray profiles)
                        foreach (var p in profiles) if (p.Type == JTokenType.String) choices.Add((string)p);
                }
            }
            catch (Exception)
            {
                // not the server's own error format (a proxy's page, an empty body): use the status instead
            }
            if (string.IsNullOrWhiteSpace(message)) message = ApiException.DefaultMessage(status);
            return new ApiException(status, string.IsNullOrWhiteSpace(code) ? null : code, message, choices);
        }
    }
}
