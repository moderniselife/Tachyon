// Crash reports: when the app crashes it saves one of these, and sends it to the server
// (POST /clients/crashes) the next time it starts signed in, so whoever looks into it sees what
// happened in the server's log instead of asking for a description.
using System;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core.Diagnostics
{
    public class CrashReport
    {
        /// <summary>Which app: always "xbox" here (the Windows PC build is the same app).</summary>
        public string App { get; set; } = "xbox";
        public string Version { get; set; }
        public string Device { get; set; }
        /// <summary>The screen (route) it was on.</summary>
        public string Screen { get; set; }
        /// <summary>When, as UTC ISO 8601.</summary>
        public string At { get; set; }
        /// <summary>One line: the error's type and message.</summary>
        public string Error { get; set; } = "";
        /// <summary>The stack trace and the inner errors.</summary>
        public string Details { get; set; }

        /// <summary>The server keeps this much of <see cref="Details"/>.</summary>
        public const int MaxDetails = 8000;

        /// <summary>
        /// A report for an exception. <paramref name="message"/> is what the platform said when the
        /// exception itself lost it (UWP's UnhandledException does that for some native errors).
        /// </summary>
        public static CrashReport From(Exception e, string message, string screen, string version, string device, DateTime atUtc)
        {
            var error = e == null
                ? (string.IsNullOrWhiteSpace(message) ? "unknown error" : message.Trim())
                : e.GetType().Name + ": " + (string.IsNullOrWhiteSpace(e.Message) ? message ?? "" : e.Message);
            var details = new StringBuilder();
            if (e != null)
            {
                details.Append(e.StackTrace ?? "(no stack trace)");
                if (!string.IsNullOrWhiteSpace(message) && message != e.Message) details.Append("\nPlatform said: ").Append(message.Trim());
                for (var inner = e.InnerException; inner != null; inner = inner.InnerException)
                    details.Append("\n--- caused by ").Append(inner.GetType().Name).Append(": ").Append(inner.Message)
                        .Append('\n').Append(inner.StackTrace ?? "(no stack trace)");
                if (e.HResult != 0) details.Append("\nHRESULT 0x").Append(e.HResult.ToString("X8"));
            }
            var d = details.ToString();
            return new CrashReport
            {
                Version = version,
                Device = device,
                Screen = screen,
                At = atUtc.ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ"),
                Error = OneLine(error, 500),
                Details = d.Length > MaxDetails ? d.Substring(0, MaxDetails) : d,
            };
        }

        static string OneLine(string s, int max)
        {
            s = (s ?? "").Replace("\r", " ").Replace("\n", " ").Trim();
            return s.Length > max ? s.Substring(0, max) : s;
        }

        /// <summary>What's saved on the device until it can be sent.</summary>
        public string ToFileText() => TachyonJson.Serialize(this);

        /// <summary>A saved report, or null when the file isn't one (then it's thrown away).</summary>
        public static CrashReport FromFileText(string text)
        {
            try
            {
                var r = TachyonJson.Deserialize<CrashReport>(text ?? "");
                return r == null || string.IsNullOrWhiteSpace(r.Error) ? null : r;
            }
            catch (Exception) { return null; }
        }
    }
}

namespace Tachyon.Core
{
    public partial class ApiClient
    {
        /// <summary>POST /clients/crashes: a crash the app saved (see Diagnostics.CrashReport).</summary>
        public Task ReportCrashAsync(Diagnostics.CrashReport report, CancellationToken ct = default(CancellationToken)) =>
            PostUnitAsync("/clients/crashes", report, ct);
    }
}
