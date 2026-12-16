using System;
using System.Collections.Generic;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>The Recordings screen's data: recordings and series rules, with cancel/delete (RecordingsVm in Android's Vms2.kt).</summary>
    public sealed class RecordingsVm : Observable
    {
        readonly ApiClient api;
        List<Recording> recordings;
        List<RecordingRule> rules = new List<RecordingRule>();
        string error;
        string notice;

        public RecordingsVm(ApiClient api) { this.api = api; }

        /// <summary>Null until the first load finishes.</summary>
        public List<Recording> Recordings { get => recordings; private set => Set(ref recordings, value); }
        public List<RecordingRule> Rules { get => rules; private set => Set(ref rules, value); }
        /// <summary>A plain sentence when loading failed (and there is nothing to show); null otherwise.</summary>
        public string Error { get => error; private set => Set(ref error, value); }
        /// <summary>A plain sentence when a cancel or delete failed.</summary>
        public string Notice { get => notice; private set => Set(ref notice, value); }

        public async Task StartAsync()
        {
            Error = null;
            var list = api.RecordingsAsync();
            var rl = api.RecordingRulesAsync();
            try { Recordings = await list; }
            catch (Exception e) { if (Recordings == null) Error = Friendly.Message(e); }
            try { Rules = await rl; }
            catch (Exception) { /* the rules are a bonus: the list still shows */ }
        }

        public async Task DeleteAsync(Recording r)
        {
            Notice = null;
            try { await api.DeleteRecordingAsync(r.Id); }
            catch (Exception e) { Notice = Friendly.Message(e); }
            await StartAsync();
        }

        public async Task DeleteRuleAsync(RecordingRule r)
        {
            Notice = null;
            try { await api.DeleteRecordingRuleAsync(r.Id); }
            catch (Exception e) { Notice = Friendly.Message(e); }
            await StartAsync();
        }
    }
}
