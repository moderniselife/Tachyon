using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core.Parties;
using Xunit;

namespace Tachyon.Core.Tests.Party
{
    public class PartySessionTests
    {
        class FakeApi : IPartyApi
        {
            public Tachyon.Core.Parties.Party Answer;
            public int Beats;
            public readonly List<string> Controls = new List<string>();
            public Exception Fail;
            public Task<Tachyon.Core.Parties.Party> PartyBeatAsync(string code, long positionMs, bool buffering, CancellationToken ct)
            {
                Beats++;
                if (Fail != null) throw Fail;
                return Task.FromResult(Answer);
            }
            public Task<Tachyon.Core.Parties.Party> PartyControlAsync(string code, bool playing, long positionMs, string titleId, CancellationToken ct)
            {
                Controls.Add(playing + "@" + positionMs + "/" + titleId);
                return Task.FromResult(Answer);
            }
            public Task LeavePartyAsync(string code, CancellationToken ct) => Task.CompletedTask;
        }

        class FakePlayer : IPartyPlayer
        {
            public string TitleId { get; set; } = "t1";
            public long PositionMs { get; set; }
            public bool Paused { get; set; } = true;
            public bool Buffering { get; set; }
            public readonly List<string> Log = new List<string>();
            public void SeekTo(long p) { PositionMs = p; Log.Add("seek " + p); }
            public void SetPlaying(bool p) { Paused = !p; Log.Add(p ? "play" : "pause"); }
            public void OpenTitle(string id) { Log.Add("open " + id); }
        }

        static Tachyon.Core.Parties.Party P(long version, bool playing = true, long now = 60_000, string title = "t1") =>
            new Tachyon.Core.Parties.Party { Code = "K7MQ2X", TitleId = title, Title = "A", Playing = playing, PositionMs = now, PositionNowMs = now, Version = version };

        [Fact]
        public async Task JoiningSeeksAndPlaysThenStaysQuiet()
        {
            long clock = 0;
            var api = new FakeApi { Answer = P(4) };
            var player = new FakePlayer();
            var s = new PartySession(api, player, P(4), () => { clock += 100; return clock; });   // each reading 100 ms later: a 100 ms round trip
            await s.BeatOnceAsync(CancellationToken.None);
            Assert.Equal(new[] { "seek 60050", "play" }, player.Log.ToArray());
            player.Log.Clear();
            await s.BeatOnceAsync(CancellationToken.None);   // in step now: nothing to do
            Assert.Empty(player.Log);
        }

        [Fact]
        public async Task FollowsAPauseAndAMoveToTheNextTitle()
        {
            var api = new FakeApi { Answer = P(4) };
            var player = new FakePlayer { Paused = false, PositionMs = 60_000 };
            var s = new PartySession(api, player, P(4), () => 0);
            await s.BeatOnceAsync(CancellationToken.None);
            player.Log.Clear();
            api.Answer = P(5, playing: false, now: 75_000);
            await s.BeatOnceAsync(CancellationToken.None);
            Assert.Equal(new[] { "seek 75000", "pause" }, player.Log.ToArray());
            player.Log.Clear();
            api.Answer = P(6, playing: true, now: 0, title: "t2");
            await s.BeatOnceAsync(CancellationToken.None);
            Assert.Equal(new[] { "open t2" }, player.Log.ToArray());
        }

        [Fact]
        public async Task OwnCommandsAreNotActedOnAgain()
        {
            var api = new FakeApi { Answer = P(4) };
            var player = new FakePlayer { Paused = false, PositionMs = 60_000 };
            var s = new PartySession(api, player, P(4), () => 0);
            await s.BeatOnceAsync(CancellationToken.None);
            player.Log.Clear();
            api.Answer = P(5, playing: false, now: 80_000);
            player.Paused = true; player.PositionMs = 80_000;
            await s.LocalControlAsync(false, 80_000, null, CancellationToken.None);
            Assert.Equal("False@80000/", api.Controls[0]);
            await s.BeatOnceAsync(CancellationToken.None);   // the server answers with the version we just made
            Assert.Empty(player.Log);
        }

        [Fact]
        public async Task PollingKeepsGoingThroughHiccupsAndStopsWhenThePartyIsGone()
        {
            var api = new FakeApi { Answer = P(4), Fail = new InvalidOperationException("down") };
            var player = new FakePlayer();
            var disconnects = 0;
            var delays = 0;
            var s = new PartySession(api, player, P(4), () => 0, (ms, ct) => { delays++; if (delays == 3) api.Fail = new PlaybackApiException(404, "not_found", "That party has ended."); return Task.CompletedTask; });
            s.Disconnected += e => disconnects++;
            await s.RunAsync(CancellationToken.None);
            Assert.Equal(1 + 1, disconnects);   // one for the outage (not repeated), one for the end
            Assert.Equal(4, api.Beats);
        }
    }
}
