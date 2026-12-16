// Lets a watch party (Core/Areas/Party/PartySession) drive a PlaybackEngine.
// Wiring, on the player screen (all on the UI thread):
//
//   var party = new PartySession(api, new EnginePartyPlayer(engine), joinedParty);
//   engine.UserCommanded += c => { var _ = party.LocalControlAsync(c.Kind != UserCommandKind.Pause && !engine.IsPaused, c.PositionMs, c.Kind == UserCommandKind.OpenedTitle ? c.TitleId : null, CancellationToken.None); };
//   var run = party.RunAsync(cts.Token);          // polls every 2 s until cts is cancelled
//
// Party-driven moves use the engine's ApplyRemote* methods, which do not raise UserCommanded, so nothing echoes back.
using System;
using Tachyon.Core.Parties;

namespace Tachyon.XboxNative.Player.Engine
{
    public sealed class EnginePartyPlayer : IPartyPlayer
    {
        readonly PlaybackEngine _engine;

        public EnginePartyPlayer(PlaybackEngine engine) { _engine = engine; }

        public string TitleId { get { return _engine.Session == null ? null : _engine.Session.Title.Id; } }
        public long PositionMs { get { return _engine.PositionMs; } }
        public bool Paused { get { return _engine.IsPaused; } }
        public bool Buffering { get { return _engine.IsBuffering; } }
        public void SeekTo(long positionMs) { _engine.ApplyRemoteSeek(positionMs); }
        public void SetPlaying(bool playing) { _engine.ApplyRemotePlaying(playing); }
        public void OpenTitle(string titleId) { var _ = _engine.OpenAsync(titleId); }
    }
}
