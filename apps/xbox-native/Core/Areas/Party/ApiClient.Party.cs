// Watch-party endpoints (docs: /parties). Base-class assumption: only the playback transport in
// Areas/Playback/ApiClient.PlaybackTransport.cs.
// Ported from apps/android .../data/ApiClient.kt (watch together) and apps/apple Party.swift.
using System;
using System.Collections.Generic;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    using Tachyon.Core.Parties;

    public partial class ApiClient : IPartyApi
    {
        public Task<Party> CreatePartyAsync(string titleId, long positionMs, bool playing, CancellationToken ct = default(CancellationToken)) =>
            PlaybackSendAsync<Party>(HttpMethod.Post, "/parties", new { titleId, positionMs = Math.Max(0, positionMs), playing }, QuickTimeout, ct);

        /// <summary>A Live TV party: everyone on the same channel.</summary>
        public Task<Party> CreateLivePartyAsync(string channelId, CancellationToken ct = default(CancellationToken)) =>
            PlaybackSendAsync<Party>(HttpMethod.Post, "/parties", new { channelId }, QuickTimeout, ct);

        public Task<Party> GetPartyAsync(string code, CancellationToken ct = default(CancellationToken)) =>
            PlaybackSendAsync<Party>(HttpMethod.Get, "/parties/" + PartySync.Normalise(code), null, QuickTimeout, ct);

        /// <summary>The poll: tell the party where this player is, get its state back.</summary>
        public Task<Party> PartyBeatAsync(string code, long positionMs, bool buffering, CancellationToken ct = default(CancellationToken)) =>
            PlaybackSendAsync<Party>(HttpMethod.Post, "/parties/" + code + "/beat", new { positionMs = Math.Max(0, positionMs), buffering }, QuickTimeout, ct);

        /// <summary>Play, pause or seek for everyone (titleId moves the party to another title).</summary>
        public Task<Party> PartyControlAsync(string code, bool playing, long positionMs, string titleId = null, CancellationToken ct = default(CancellationToken)) =>
            PlaybackSendAsync<Party>(HttpMethod.Post, "/parties/" + code + "/control", new { playing, positionMs = Math.Max(0, positionMs), titleId }, QuickTimeout, ct);

        /// <summary>A Live TV party: move everyone to another channel.</summary>
        public Task<Party> PartyChannelAsync(string code, string channelId, CancellationToken ct = default(CancellationToken)) =>
            PlaybackSendAsync<Party>(HttpMethod.Post, "/parties/" + code + "/control", new { channelId }, QuickTimeout, ct);

        public Task LeavePartyAsync(string code, CancellationToken ct = default(CancellationToken)) =>
            PlaybackSendRawAsync(HttpMethod.Post, "/parties/" + code + "/leave", new { }, QuickTimeout, ct);

        /// <summary>The link a friend opens to join (the web app's /party page).</summary>
        public string PartyLink(string code) => BaseUrl + "/party/" + code;
    }
}
