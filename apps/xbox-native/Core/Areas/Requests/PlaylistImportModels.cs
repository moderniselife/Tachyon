using System;
using System.Collections.Generic;
using System.Linq;

namespace Tachyon.Core
{
    // Importing a playlist from YouTube (Android's PlaylistImport.kt). Named Rq... like the other request types.

    /// <summary>How far an import has got: songs ready in the playlist, requested, waiting for the daily limit, not looked up yet, or not found.</summary>
    public sealed class RqImportProgress
    {
        public int Total { get; set; }
        public int Ready { get; set; }
        public int Requested { get; set; }
        public int Queued { get; set; }
        public int Finding { get; set; }
        public int NotFound { get; set; }

        public double Fraction => Total > 0 ? (double)Ready / Total : 0;
    }

    public sealed class RqImportUnmatched
    {
        public int Position { get; set; }
        public string Title { get; set; } = "";
        public string Artist { get; set; }
        public string Reason { get; set; }
        public string Status { get; set; } = "";
    }

    /// <summary>A playlist being imported (GET /music/imports).</summary>
    public sealed class RqPlaylistImport
    {
        public string Id { get; set; } = "";
        public string PlaylistId { get; set; } = "";
        public string Title { get; set; }
        /// <summary>off, add (only new songs) or mirror (add and remove so it matches).</summary>
        public string SyncMode { get; set; } = "off";
        /// <summary>fetching, working, done or failed.</summary>
        public string State { get; set; } = "working";
        public string Error { get; set; }
        public bool Truncated { get; set; }
        public int MaxTracks { get; set; }
        public RqImportProgress Progress { get; set; } = new RqImportProgress();
        public string ProgressText { get; set; } = "";
        public string LimitMessage { get; set; }
        public List<RqImportUnmatched> Unmatched { get; set; } = new List<RqImportUnmatched>();

        public bool IsBusy => State == "fetching" || State == "working";
    }

    public sealed class RqImportLimit
    {
        public int Daily { get; set; }
        public int Used { get; set; }
        public int Remaining { get; set; }
    }

    public sealed class RqPlaylistImports
    {
        public bool Enabled { get; set; } = true;
        public bool Youtube { get; set; } = true;
        public RqImportLimit Limit { get; set; } = new RqImportLimit();
        public List<RqPlaylistImport> Imports { get; set; } = new List<RqPlaylistImport>();

        public bool AnyBusy => Imports.Any(i => i.IsBusy);
    }

    public sealed class RqSyncChoice
    {
        public string Mode { get; set; }
        public string Label { get; set; }
        public string Hint { get; set; }
    }

    public static class RqImportLogic
    {
        public static readonly IReadOnlyList<RqSyncChoice> SyncChoices = new[]
        {
            new RqSyncChoice { Mode = "off", Label = "Don't keep in sync", Hint = "Import once." },
            new RqSyncChoice { Mode = "add", Label = "Add new songs", Hint = "Songs added to the original playlist are added here too." },
            new RqSyncChoice { Mode = "mirror", Label = "Add and remove", Hint = "The playlist always matches the original. Songs taken out there leave this playlist; your library keeps the files." },
        };

        public static string Status(RqPlaylistImport i)
        {
            switch (i.State)
            {
                case "fetching": return "Reading the playlist…";
                case "failed": return i.Error ?? "Couldn't read that playlist.";
                case "done": return "Finished";
                default: return "Working on it";
            }
        }

        /// <summary>Whether the text looks like a YouTube playlist link worth sending (the server checks it properly).</summary>
        public static bool LooksLikePlaylistLink(string s)
        {
            var t = (s ?? "").Trim();
            return System.Text.RegularExpressions.Regex.IsMatch(t, @"(^|//|\.)(music\.)?(youtube\.com|youtu\.be)", System.Text.RegularExpressions.RegexOptions.IgnoreCase)
                && t.Contains("list=");
        }

        /// <summary>What a screen shows of the imports: equal while nothing visible changed, so a poll doesn't redraw (and take focus from the link box).</summary>
        public static string Signature(RqPlaylistImports d) =>
            d == null ? "" : d.Enabled + "|" + d.Youtube + "|" + d.Limit.Used + "/" + d.Limit.Daily + "|"
                + string.Join(";", d.Imports.Select(i => string.Join(",", i.Id, i.Title, i.State, i.Error, i.SyncMode, i.ProgressText, i.LimitMessage, i.Unmatched.Count, i.Truncated)));
    }
}
