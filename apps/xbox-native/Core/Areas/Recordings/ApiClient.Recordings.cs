using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    // DVR calls (Android's ApiClient.kt: recordings, deleteRecording, rules, deleteRule).
    public partial class ApiClient
    {
        /// <summary>GET /livetv/recordings: scheduled, running and finished recordings.</summary>
        public async Task<List<Recording>> RecordingsAsync(CancellationToken ct = default(CancellationToken))
        {
            var r = await GetAsync<RecordingList>("/livetv/recordings", ct: ct).ConfigureAwait(false);
            return r?.Items ?? new List<Recording>();
        }

        /// <summary>DELETE /livetv/recordings/{id}: cancels a scheduled one, deletes a finished one.</summary>
        public Task DeleteRecordingAsync(string id, CancellationToken ct = default(CancellationToken)) =>
            DeleteAsync("/livetv/recordings/" + Uri.EscapeDataString(id ?? ""), ct);

        /// <summary>GET /livetv/rules: the series rules.</summary>
        public async Task<List<RecordingRule>> RecordingRulesAsync(CancellationToken ct = default(CancellationToken))
        {
            var r = await GetAsync<RecordingRuleList>("/livetv/rules", ct: ct).ConfigureAwait(false);
            return r?.Items ?? new List<RecordingRule>();
        }

        /// <summary>DELETE /livetv/rules/{id}.</summary>
        public Task DeleteRecordingRuleAsync(string id, CancellationToken ct = default(CancellationToken)) =>
            DeleteAsync("/livetv/rules/" + Uri.EscapeDataString(id ?? ""), ct);
    }
}
