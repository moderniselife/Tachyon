using System.Linq;
using System.Net;
using System.Threading.Tasks;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class RecordingsTests
    {
        const string List = "{\"items\":[{\"id\":\"r1\",\"channelName\":\"Seven\",\"title\":\"News\",\"episodeNum\":\"S1E2\",\"start\":\"2026-12-17T09:00:00Z\",\"stop\":\"2026-12-17T10:00:00Z\",\"state\":\"recorded\",\"titleId\":\"t9\"},"
            + "{\"id\":\"r2\",\"channelName\":\"Nine\",\"title\":\"Film\",\"start\":\"2026-12-18T09:00:00Z\",\"stop\":\"2026-12-18T10:00:00Z\",\"state\":\"conflict\",\"detail\":\"no free tuner\"}]}";
        const string Rules = "{\"items\":[{\"id\":\"u1\",\"title\":\"News\",\"newOnly\":true}]}";

        [Fact]
        public async Task LoadsRecordingsAndRules()
        {
            var h = new StubHandler().Json(List).Json(Rules);
            var vm = new RecordingsVm(Make.Api(h));
            await vm.StartAsync();
            Assert.Equal(2, vm.Recordings.Count);
            Assert.Equal("News  (new only)", RecordingsLogic.RuleLine(vm.Rules.Single()));
            Assert.Contains(h.Requests, q => q.PathAndQuery == "/api/v1/livetv/recordings");
            Assert.Contains(h.Requests, q => q.PathAndQuery == "/api/v1/livetv/rules");
        }

        [Fact]
        public async Task OnlyFinishedRecordingsWithATitlePlay()
        {
            var vm = new RecordingsVm(Make.Api(new StubHandler().Json(List).Json(Rules)));
            await vm.StartAsync();
            Assert.True(RecordingsLogic.CanPlay(vm.Recordings[0]));
            Assert.False(RecordingsLogic.CanPlay(vm.Recordings[1]));
            Assert.Equal("Delete", RecordingsLogic.ActionLabel(vm.Recordings[0]));
            Assert.Equal("Cancel", RecordingsLogic.ActionLabel(vm.Recordings[1]));
            Assert.Equal("News  S1E2", RecordingsLogic.TitleLine(vm.Recordings[0]));
            Assert.Equal("Recorded  ·  select to play", RecordingsLogic.StateLine(vm.Recordings[0]));
            Assert.Equal("Conflict - no free tuner", RecordingsLogic.StateLine(vm.Recordings[1]));
            Assert.Equal("warn", RecordingsLogic.Tone(vm.Recordings[1]));
        }

        [Fact]
        public async Task DeleteSendsDeleteThenReloads()
        {
            var h = new StubHandler().Json(List).Json(Rules).Empty().Json("{\"items\":[]}").Json(Rules);
            var vm = new RecordingsVm(Make.Api(h));
            await vm.StartAsync();
            await vm.DeleteAsync(vm.Recordings[1]);
            var del = h.Requests[2];
            Assert.Equal("DELETE", del.Method.Method);
            Assert.Equal("/api/v1/livetv/recordings/r2", del.PathAndQuery);
            Assert.Empty(vm.Recordings);
            Assert.Null(vm.Notice);
        }

        [Fact]
        public async Task AFailedDeleteSaysSo()
        {
            var h = new StubHandler().Json(List).Json(Rules).Json("{\"error\":\"nope\"}", HttpStatusCode.InternalServerError).Json(List).Json(Rules);
            var vm = new RecordingsVm(Make.Api(h));
            await vm.StartAsync();
            await vm.DeleteAsync(vm.Recordings[0]);
            Assert.NotNull(vm.Notice);
            Assert.Equal(2, vm.Recordings.Count);
        }

        [Fact]
        public async Task ALoadFailureIsAnError()
        {
            var vm = new RecordingsVm(Make.Api(new StubHandler().Json("{}", HttpStatusCode.InternalServerError).Json(Rules)));
            await vm.StartAsync();
            Assert.Null(vm.Recordings);
            Assert.NotNull(vm.Error);
        }

        [Fact]
        public async Task DeleteRuleCallsTheRuleRoute()
        {
            var h = new StubHandler().Empty();
            await Make.Api(h).DeleteRecordingRuleAsync("u1");
            Assert.Equal("/api/v1/livetv/rules/u1", h.Requests[0].PathAndQuery);
        }
    }
}
