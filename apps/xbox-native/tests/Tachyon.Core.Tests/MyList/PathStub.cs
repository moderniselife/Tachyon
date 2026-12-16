using System;
using System.Collections.Generic;
using System.Net;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core.Tests
{
    /// <summary>
    /// A fake network that answers by method and path (the answer queue of StubHandler depends on the order
    /// requests arrive, which screens that load several things side by side don't promise).
    /// </summary>
    sealed class PathStub : HttpMessageHandler
    {
        readonly Dictionary<string, Func<Sent, (HttpStatusCode, string)>> routes = new Dictionary<string, Func<Sent, (HttpStatusCode, string)>>();
        public readonly List<Sent> Requests = new List<Sent>();

        public PathStub On(string method, string path, string json, HttpStatusCode status = HttpStatusCode.OK)
        {
            routes[method + " " + path] = s => (status, json);
            return this;
        }

        public PathStub On(string method, string path, Func<Sent, string> json)
        {
            routes[method + " " + path] = s => (HttpStatusCode.OK, json(s));
            return this;
        }

        public PathStub On(string method, string path, Func<Sent, (HttpStatusCode, string)> answer)
        {
            routes[method + " " + path] = answer;
            return this;
        }

        public ApiClient Api() => new ApiClient(() => new Conn("http://srv:8790", "tok", "p2"), this) { TzOffsetMinutes = () => 120 };

        public IEnumerable<Sent> To(string method, string path)
        {
            foreach (var r in Requests) if (r.Method.Method == method && r.Uri.AbsolutePath == "/api/v1" + path) yield return r;
        }

        protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken ct)
        {
            var sent = new Sent
            {
                Method = request.Method, Uri = request.RequestUri, Request = request,
                Body = request.Content == null ? null : await request.Content.ReadAsStringAsync(),
            };
            lock (Requests) Requests.Add(sent);
            var key = request.Method.Method + " " + request.RequestUri.AbsolutePath.Substring("/api/v1".Length);
            if (!routes.TryGetValue(key, out var answer))
                return new HttpResponseMessage(HttpStatusCode.NotFound) { Content = new StringContent("{\"error\":\"nothing here\"}", System.Text.Encoding.UTF8, "application/json") };
            var (status, body) = answer(sent);
            var res = new HttpResponseMessage(status);
            if (body != null) res.Content = new StringContent(body, System.Text.Encoding.UTF8, "application/json");
            return res;
        }
    }
}
