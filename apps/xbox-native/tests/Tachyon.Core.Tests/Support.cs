using System;
using System.Collections.Generic;
using System.IO;
using System.Net;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core.Tests
{
    static class Fixture
    {
        // read from the source folder, so the test project file needs no copy rules
        static readonly string Folder = Where();

        static string Where([System.Runtime.CompilerServices.CallerFilePath] string here = "")
            => Path.Combine(Path.GetDirectoryName(here), "Fixtures");

        public static string Read(string name) => File.ReadAllText(Path.Combine(Folder, name));
    }

    /// <summary>What the client sent, captured before the request was disposed.</summary>
    sealed class Sent
    {
        public HttpMethod Method;
        public Uri Uri;
        public string Body;
        public HttpRequestMessage Request;
        public string Header(string name) => Request.Headers.TryGetValues(name, out var v) ? string.Join(",", v) : null;
        public string PathAndQuery => Uri.PathAndQuery;
    }

    /// <summary>A fake network: answers from a queue and records every request.</summary>
    sealed class StubHandler : HttpMessageHandler
    {
        readonly Queue<Func<HttpRequestMessage, CancellationToken, Task<HttpResponseMessage>>> answers = new Queue<Func<HttpRequestMessage, CancellationToken, Task<HttpResponseMessage>>>();
        public readonly List<Sent> Requests = new List<Sent>();

        public StubHandler Json(string body, HttpStatusCode status = HttpStatusCode.OK)
        {
            answers.Enqueue((r, ct) => Task.FromResult(new HttpResponseMessage(status) { Content = new StringContent(body, System.Text.Encoding.UTF8, "application/json") }));
            return this;
        }

        public StubHandler Empty(HttpStatusCode status = HttpStatusCode.NoContent)
        {
            answers.Enqueue((r, ct) => Task.FromResult(new HttpResponseMessage(status)));
            return this;
        }

        /// <summary>An answer with this many bytes of body (a download).</summary>
        public StubHandler Bytes(int count)
        {
            answers.Enqueue((r, ct) => Task.FromResult(new HttpResponseMessage(HttpStatusCode.OK) { Content = new ByteArrayContent(new byte[count]) }));
            return this;
        }

        /// <summary>A download that sends two chunks of this size, then stalls for this long (a slow link).</summary>
        public StubHandler Slow(int chunk, TimeSpan stall)
        {
            answers.Enqueue((r, ct) => Task.FromResult(new HttpResponseMessage(HttpStatusCode.OK) { Content = new StreamContent(new StallingStream(chunk, stall)) }));
            return this;
        }

        sealed class StallingStream : System.IO.Stream
        {
            readonly int chunk; readonly TimeSpan stall; int reads;
            public StallingStream(int chunk, TimeSpan stall) { this.chunk = chunk; this.stall = stall; }
            public override async Task<int> ReadAsync(byte[] buffer, int offset, int count, CancellationToken cancellationToken)
            {
                if (++reads <= 2) return Math.Min(chunk, count);
                await Task.Delay(stall, cancellationToken);
                return 0;
            }
            public override bool CanRead => true;
            public override bool CanSeek => false;
            public override bool CanWrite => false;
            public override long Length => throw new NotSupportedException();
            public override long Position { get => throw new NotSupportedException(); set => throw new NotSupportedException(); }
            public override void Flush() { }
            public override int Read(byte[] buffer, int offset, int count) => throw new NotSupportedException();
            public override long Seek(long offset, System.IO.SeekOrigin origin) => throw new NotSupportedException();
            public override void SetLength(long value) => throw new NotSupportedException();
            public override void Write(byte[] buffer, int offset, int count) => throw new NotSupportedException();
        }

        public StubHandler Throw(Exception e)
        {
            answers.Enqueue((r, ct) => Task.FromException<HttpResponseMessage>(e));
            return this;
        }

        /// <summary>Never answers until the request is cancelled (a server that is too slow).</summary>
        public StubHandler Hang()
        {
            answers.Enqueue(async (r, ct) => { await Task.Delay(Timeout.Infinite, ct); return null; });
            return this;
        }

        protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
        {
            Requests.Add(new Sent
            {
                Method = request.Method,
                Uri = request.RequestUri,
                Body = request.Content == null ? null : await request.Content.ReadAsStringAsync(),
                Request = request,
            });
            if (answers.Count == 0) throw new InvalidOperationException("No answer was queued for " + request.RequestUri);
            return await answers.Dequeue()(request, cancellationToken);
        }
    }

    static class Make
    {
        public static ApiClient Api(StubHandler h, string token = "tok", string profile = "p2", string server = "http://srv:8790")
            => new ApiClient(() => new Conn(server, token, profile), h) { TzOffsetMinutes = () => 120 };

        public static TachyonSession Session(StubHandler h, out MemoryKeyValueStore plain, out MemoryKeyValueStore secret)
        {
            plain = new MemoryKeyValueStore(); secret = new MemoryKeyValueStore();
            return new TachyonSession(plain, secret, h);
        }
    }
}
