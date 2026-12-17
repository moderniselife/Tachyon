using System;
using Tachyon.Core.Diagnostics;
using Xunit;

namespace Tachyon.Core.Tests.Diagnostics
{
    public class CrashReportTests
    {
        static Exception Thrown()
        {
            try
            {
                try { throw new InvalidOperationException("the media source failed"); }
                catch (Exception inner) { throw new NullReferenceException("player was null", inner); }
            }
            catch (Exception e) { return e; }
        }

        [Fact]
        public void Says_what_where_and_why()
        {
            var at = new DateTime(2026, 12, 17, 3, 48, 0, DateTimeKind.Utc);
            var r = CrashReport.From(Thrown(), null, "player", "1.0.3.0", "Windows.Xbox (Xbox Series X)", at);
            Assert.Equal("xbox", r.App);
            Assert.Equal("NullReferenceException: player was null", r.Error);
            Assert.Equal("player", r.Screen);
            Assert.Equal("2026-12-17T03:48:00Z", r.At);
            Assert.Contains("Thrown", r.Details); // the stack trace names where it was thrown
            Assert.Contains("caused by InvalidOperationException: the media source failed", r.Details);
        }

        [Fact]
        public void Keeps_the_platforms_message_when_the_exception_lost_it()
        {
            var r = CrashReport.From(null, "Catastrophic failure", null, null, null, DateTime.UtcNow);
            Assert.Equal("Catastrophic failure", r.Error);
            var withBoth = CrashReport.From(new Exception(""), "Element not found.", null, null, null, DateTime.UtcNow);
            Assert.Equal("Exception: Element not found.", withBoth.Error);
        }

        [Fact]
        public void Long_details_are_cut_and_the_error_stays_one_line()
        {
            var r = CrashReport.From(new Exception("line one\nline two"), new string('x', 20000), null, null, null, DateTime.UtcNow);
            Assert.DoesNotContain("\n", r.Error);
            Assert.True(r.Details.Length <= CrashReport.MaxDetails);
        }

        [Fact]
        public void Survives_the_trip_through_its_file()
        {
            var r = CrashReport.From(Thrown(), null, "home", "1.0.0.0", "Windows.Desktop", DateTime.UtcNow);
            var back = CrashReport.FromFileText(r.ToFileText());
            Assert.Equal(r.Error, back.Error);
            Assert.Equal(r.Details, back.Details);
            Assert.Null(CrashReport.FromFileText("not json"));
            Assert.Null(CrashReport.FromFileText("{\"error\":\"\"}"));
            Assert.Contains("\"error\":", r.ToFileText()); // the server's field names (camelCase)
        }
    }
}
