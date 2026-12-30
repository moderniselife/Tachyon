// The connection test: what the server's /connection routes send (docs/api.md, "Connection test").
// Decoding is tolerant: unknown fields are ignored and a missing one keeps its default.
using System;
using System.Collections.Generic;
using System.Globalization;

namespace Tachyon.Core
{
    /// <summary>What the numbers mean, in the server's words (the same in every app).</summary>
    public sealed class ConnectionVerdict
    {
        public string Code { get; set; } = "";
        public string Text { get; set; } = "";
        public double? NeedMbps { get; set; }
    }

    /// <summary>GET /connection/verdict.</summary>
    public sealed class DeviceVerdictReply
    {
        public ConnectionVerdict Verdict { get; set; } = new ConnectionVerdict();
    }

    /// <summary>GET /connection/sample-title: the title this profile played last (both null when there is none).</summary>
    public sealed class SampleTitle
    {
        public string TitleId { get; set; }
        public string Name { get; set; }
    }

    /// <summary>GET /titles/{id}/connection-test: the server read a short sample from where the file lives.</summary>
    public sealed class TitleConnectionTest
    {
        public string TitleId { get; set; } = "";
        public string FileId { get; set; } = "";
        /// <summary>local, remote or friend.</summary>
        public string SourceKind { get; set; } = "";
        /// <summary>Where the file lives, in words.</summary>
        public string SourceLabel { get; set; } = "";
        public double? BitrateMbps { get; set; }
        public double? SourceMbps { get; set; }
        public long? FirstByteMs { get; set; }
        public long? SampleBytes { get; set; }
        public bool SourceTested { get; set; }
        public double? ClientMbps { get; set; }
        public double? PingMs { get; set; }
        public ConnectionVerdict Verdict { get; set; } = new ConnectionVerdict();
    }

    /// <summary>How many bytes arrived after the first chunk of a test download, and how long they took.</summary>
    public sealed class ConnectionRead
    {
        public long Bytes { get; set; }
        public TimeSpan Elapsed { get; set; }
    }

    /// <summary>A finished test.</summary>
    public sealed class ConnectionResult
    {
        public double DeviceMbps { get; set; }
        public double PingMs { get; set; }
        public ConnectionVerdict Device { get; set; } = new ConnectionVerdict();
        /// <summary>Null when no title was tested.</summary>
        public TitleConnectionTest Title { get; set; }
        /// <summary>The title the test used when Settings picked the last played one.</summary>
        public string TitleName { get; set; }

        /// <summary>The sentence to show: the title's verdict when one was made, else the device's.</summary>
        public ConnectionVerdict Verdict => Title?.Verdict ?? Device;
    }

    /// <summary>The arithmetic and wording of the connection test.</summary>
    public static class ConnectionLogic
    {
        // How long each step may take. A slow link must not make the test slow: it stops reading at the
        // budget and works with what arrived (the same numbers in every app).
        public const int Pings = 3;
        public static readonly TimeSpan PingBudget = TimeSpan.FromSeconds(2);
        public static readonly TimeSpan DownloadBudget = TimeSpan.FromSeconds(3);
        public const int MaxReads = 3;
        /// <summary>A device this fast needs no more reading: nothing plays faster than this.</summary>
        public const double EnoughMbps = 60;
        /// <summary>The server reads from the source for at most 6 seconds.</summary>
        public static readonly TimeSpan TitleTestBudget = TimeSpan.FromSeconds(12);

        /// <summary>Whether to take another download after reads of them in elapsed, the last at mbps.</summary>
        public static bool MoreReads(int reads, TimeSpan elapsed, double mbps)
            => reads < MaxReads && elapsed < DownloadBudget && mbps < EnoughMbps;

        public static double Median(IList<double> xs)
        {
            if (xs == null || xs.Count == 0) return 0;
            var s = new List<double>(xs);
            s.Sort();
            return s[s.Count / 2];
        }

        /// <summary>Mbit/s of bytes read in a time; 0 when nothing measurable arrived.</summary>
        public static double Mbps(long bytes, TimeSpan elapsed)
        {
            if (bytes <= 0 || elapsed <= TimeSpan.Zero) return 0;
            return bytes * 8.0 / elapsed.TotalSeconds / 1e6;
        }

        /// <summary>Mbit/s over several downloads.</summary>
        public static double Mbps(IEnumerable<ConnectionRead> reads)
        {
            long bytes = 0;
            var time = TimeSpan.Zero;
            foreach (var r in reads) { bytes += r.Bytes; time += r.Elapsed; }
            return Mbps(bytes, time);
        }

        static string One(double v) => v.ToString("0.0", CultureInfo.InvariantCulture);

        /// <summary>"42.0 Mbit/s (5.3 MB/s)".</summary>
        public static string SpeedText(double mbps)
        {
            var m = mbps >= 100 ? Math.Round(mbps, MidpointRounding.AwayFromZero).ToString("0", CultureInfo.InvariantCulture) : One(mbps);
            return m + " Mbit/s (" + One(mbps / 8) + " MB/s)";
        }

        /// <summary>The result as label and value lines.</summary>
        public static List<KeyValuePair<string, string>> Lines(ConnectionResult r)
        {
            var list = new List<KeyValuePair<string, string>>();
            void Add(string k, string v) => list.Add(new KeyValuePair<string, string>(k, v));
            Add("Your device to Tachyon", SpeedText(r.DeviceMbps) + ", delay " + Math.Round(r.PingMs, MidpointRounding.AwayFromZero).ToString("0", CultureInfo.InvariantCulture) + " ms");
            var t = r.Title;
            if (t != null)
            {
                if (t.SourceTested && t.SourceMbps.HasValue)
                    Add("Tachyon to where this is stored", SpeedText(t.SourceMbps.Value) + (t.FirstByteMs.HasValue ? ", first data after " + t.FirstByteMs.Value.ToString(CultureInfo.InvariantCulture) + " ms" : ""));
                Add("Stored on", t.SourceLabel + (t.SourceTested ? "" : " (not tested from here)"));
                if (t.Verdict.NeedMbps.HasValue) Add("This needs about", One(t.Verdict.NeedMbps.Value) + " Mbit/s");
            }
            if (!string.IsNullOrEmpty(r.TitleName)) Add("Tested with", r.TitleName);
            return list;
        }

        /// <summary>What to tell someone when a test could not finish.</summary>
        public static string ErrorText(string message)
            => string.IsNullOrWhiteSpace(message)
                ? "The test did not finish. Check that you are online and try again."
                : message + " Check that you are online and try again.";
    }
}
