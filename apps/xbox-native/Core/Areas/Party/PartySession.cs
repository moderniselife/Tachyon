// The watch-party client: polls the server (no websocket) and keeps one player in step.
// Port of the web / Android party loop (apps/android .../ui/PlayerScreen.kt and data/Party.kt).
// Nothing here touches Windows or the clock directly, so it is unit-tested with fakes.
using System;
using System.Diagnostics;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core.Parties
{
    /// <summary>The server calls a party session makes. ApiClient implements it.</summary>
    public interface IPartyApi
    {
        Task<Party> PartyBeatAsync(string code, long positionMs, bool buffering, CancellationToken ct);
        Task<Party> PartyControlAsync(string code, bool playing, long positionMs, string titleId, CancellationToken ct);
        Task LeavePartyAsync(string code, CancellationToken ct);
    }

    /// <summary>The player a party drives (the PlaybackEngine, through a small adapter in the app).</summary>
    public interface IPartyPlayer
    {
        /// <summary>The title being played now.</summary>
        string TitleId { get; }
        long PositionMs { get; }
        bool Paused { get; }
        bool Buffering { get; }
        void SeekTo(long positionMs);
        void SetPlaying(bool playing);
        /// <summary>The party moved to another title: open it (resumes at the party's place).</summary>
        void OpenTitle(string titleId);
    }

    public static class PartyClock
    {
        /// <summary>Half of a beat's round trip, never negative and capped so a stall does not fling the player about.</summary>
        public static long HalfTripMs(long sentAtMs, long receivedAtMs) => Math.Max(0, Math.Min(2000, (receivedAtMs - sentAtMs) / 2));
    }

    /// <summary>
    /// Join or host a party, then call RunAsync (poll loop) until cancelled or the user leaves.
    /// Local play, pause, seek and next-title go out through LocalControlAsync.
    /// Start RunAsync from the UI thread: it stays on it, so the player is only touched there.
    /// </summary>
    public sealed class PartySession
    {
        public const int PollIntervalMs = 2000;

        readonly IPartyApi _api;
        readonly IPartyPlayer _player;
        readonly Func<long> _nowMs;
        readonly Func<int, CancellationToken, Task> _delay;
        long? _lastVersion;
        string _partyTitleBefore;

        public PartySession(IPartyApi api, IPartyPlayer player, Party joined, Func<long> nowMs = null, Func<int, CancellationToken, Task> delay = null)
        {
            _api = api;
            _player = player;
            Party = joined;
            _nowMs = nowMs ?? (() => Stopwatch.GetTimestamp() * 1000 / Stopwatch.Frequency);
            _delay = delay ?? ((ms, ct) => Task.Delay(ms, ct));
        }

        /// <summary>The party as last heard.</summary>
        public Party Party { get; private set; }
        public string Code => Party.Code;

        /// <summary>Raised on every answer from the server (members, title, who changed what), from the polling thread.</summary>
        public event Action<Party> Updated;
        /// <summary>Raised when polling cannot reach the server.</summary>
        public event Action<Exception> Disconnected;

        /// <summary>The party opens in step with the player: it just joined, so the first answer always counts as new.</summary>
        public async Task BeatOnceAsync(CancellationToken ct)
        {
            var sent = _nowMs();
            var p = await _api.PartyBeatAsync(Code, _player.PositionMs, _player.Buffering, ct);
            if (p == null) return;
            var half = PartyClock.HalfTripMs(sent, _nowMs());
            Apply(p, half);
        }

        /// <summary>Applies one answer from the party to the player (public so it can be tested without a loop).</summary>
        public PartyStep Apply(Party p, long halfTripMs)
        {
            var step = PartySync.Step(p, _player.TitleId, _player.PositionMs, _player.Paused, _lastVersion, _partyTitleBefore, halfTripMs);
            Party = p;
            _partyTitleBefore = p.TitleId;
            if (step.Open != null) { _lastVersion = p.Version; _player.OpenTitle(step.Open); }
            else
            {
                _lastVersion = p.Version;
                if (step.SeekMs.HasValue) _player.SeekTo(step.SeekMs.Value);
                if (step.Play.HasValue) _player.SetPlaying(step.Play.Value);
            }
            if (step.Announce) { var _ = AnnounceAsync(); }
            Updated?.Invoke(p);
            return step;
        }

        async Task AnnounceAsync()
        {
            try { await LocalControlAsync(!_player.Paused, _player.PositionMs, _player.TitleId, CancellationToken.None); }
            catch (Exception) { /* the next beat tries again */ }
        }

        /// <summary>The user played, paused, sought or moved on: tell everyone. Pass titleId only when the title changed.</summary>
        public async Task LocalControlAsync(bool playing, long positionMs, string titleId, CancellationToken ct)
        {
            var p = await _api.PartyControlAsync(Code, playing, positionMs, titleId, ct);
            if (p == null) return;
            // Our own command: do not act on it again, only remember it.
            _lastVersion = p.Version;
            _partyTitleBefore = p.TitleId;
            Party = p;
            Updated?.Invoke(p);
        }

        /// <summary>Beats every PollIntervalMs until cancelled. Server hiccups raise Disconnected once and keep trying.</summary>
        public async Task RunAsync(CancellationToken ct)
        {
            var down = false;
            while (!ct.IsCancellationRequested)
            {
                try
                {
                    await BeatOnceAsync(ct);
                    down = false;
                }
                catch (OperationCanceledException) { break; }
                catch (PlaybackApiException e) when (e.Status == 404) { Disconnected?.Invoke(e); break; }   // the party is over
                catch (Exception e)
                {
                    if (!down) { down = true; Disconnected?.Invoke(e); }
                }
                try { await _delay(PollIntervalMs, ct); }
                catch (OperationCanceledException) { break; }
            }
        }

        public Task LeaveAsync() => _api.LeavePartyAsync(Code, CancellationToken.None);
    }
}
