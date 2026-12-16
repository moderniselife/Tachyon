using System.Collections.Generic;

namespace Tachyon.Core
{
    // The DVR as the server sends it (crates/api/src/livetv.rs, under /livetv; Android's Models2.kt Recording and Rule).
    // Unknown fields are ignored and missing ones keep these defaults. Times are ISO 8601 text.

    public sealed class Recording
    {
        public string Id { get; set; } = "";
        public string RuleId { get; set; }
        public string ChannelId { get; set; }
        public string ProgrammeId { get; set; }
        public string ChannelName { get; set; } = "";
        public string Title { get; set; } = "";
        public string Subtitle { get; set; }
        public string Description { get; set; }
        public string EpisodeNum { get; set; }
        public string Icon { get; set; }
        public bool IsNew { get; set; }
        public string Start { get; set; } = "";
        public string Stop { get; set; } = "";
        /// <summary>scheduled | conflict | recording | recorded | failed | cancelled</summary>
        public string State { get; set; } = "scheduled";
        public string Detail { get; set; }
        public long? SizeBytes { get; set; }
        /// <summary>The library title a finished recording became; it plays through the player route.</summary>
        public string TitleId { get; set; }
    }

    public sealed class RecordingList
    {
        public List<Recording> Items { get; set; } = new List<Recording>();
    }

    /// <summary>A series rule: record every showing of a programme.</summary>
    public sealed class RecordingRule
    {
        public string Id { get; set; } = "";
        public string Kind { get; set; } = "series";
        public string Title { get; set; }
        public string Keyword { get; set; }
        public string ChannelId { get; set; }
        public bool NewOnly { get; set; }
        public bool Enabled { get; set; } = true;
    }

    public sealed class RecordingRuleList
    {
        public List<RecordingRule> Items { get; set; } = new List<RecordingRule>();
    }
}
