using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;

namespace Tachyon.Core
{
    // AI dubbing (the web app's api/ai.ts, Android's ApiClient dub calls).
    public partial class ApiClient
    {
        static readonly TimeSpan DubTimeout = TimeSpan.FromSeconds(8);

        /// <summary>GET /ai/status. Never an error on the server; null here when it cannot be asked (an older server).</summary>
        public async Task<AiStatus> AiStatusAsync(CancellationToken ct = default(CancellationToken))
        {
            try { return await GetAsync<AiStatus>("/ai/status", timeout: DubTimeout, ct: ct).ConfigureAwait(false); }
            catch (Exception) when (!ct.IsCancellationRequested) { return null; }
        }

        /// <summary>GET /ai/dub/languages: what this profile can be dubbed into. Null when it cannot be asked (an older server has no dubbing).</summary>
        public async Task<DubLanguages> DubLanguagesAsync(CancellationToken ct = default(CancellationToken))
        {
            try { return await GetAsync<DubLanguages>("/ai/dub/languages", timeout: DubTimeout, ct: ct).ConfigureAwait(false); }
            catch (Exception) when (!ct.IsCancellationRequested) { return null; }
        }

        /// <summary>POST /ai/dub/start: starts (or joins) the dub of a play session. positionMs is where the viewer is.</summary>
        public Task<DubStatus> DubStartAsync(string sessionId, string language, string mix, long positionMs, CancellationToken ct = default(CancellationToken))
        {
            var o = new JObject { ["session"] = sessionId, ["language"] = language, ["positionMs"] = Math.Max(0, positionMs) };
            if (!string.IsNullOrEmpty(mix)) o["mix"] = mix;
            return PostAsync<DubStatus>("/ai/dub/start", o, ct);
        }

        /// <summary>GET /ai/dub/{session}/status. Null when it cannot be asked right now.</summary>
        public async Task<DubStatus> DubStatusAsync(string sessionId, CancellationToken ct = default(CancellationToken))
        {
            try { return await GetAsync<DubStatus>("/ai/dub/" + Uri.EscapeDataString(sessionId) + "/status", timeout: DubTimeout, ct: ct).ConfigureAwait(false); }
            catch (Exception) when (!ct.IsCancellationRequested) { return null; }
        }

        /// <summary>The profile's dub language ("" or null clears it) and mix ("duck" or "voice"); only what is given is sent.</summary>
        public Task<Preferences> SetDubPreferencesAsync(string language = null, string mix = null, bool clearLanguage = false)
        {
            var o = new JObject();
            if (clearLanguage) o["dubLanguage"] = JValue.CreateNull();
            else if (!string.IsNullOrEmpty(language)) o["dubLanguage"] = language;
            if (!string.IsNullOrEmpty(mix)) o["dubMix"] = mix;
            return PutAsync<Preferences>("/preferences", o);
        }
    }
}
