using System;
using System.Collections.Generic;
using System.Linq;

namespace Tachyon.Core.Playback
{
    /// <summary>
    /// Which other version to try when a stream will not open; the same rules as the Apple and Android apps: the heaviest untried
    /// version that is lighter than the one that failed, else the lightest untried one, and never one that already failed.
    /// One per title: start a new one (or <see cref="Reset"/>) when the title changes.
    /// </summary>
    public sealed class StreamRecovery
    {
        /// <summary>Automatic switches allowed a title, so a bad title cannot loop.</summary>
        public const int MaxAutomatic = 1;

        readonly HashSet<string> _failed = new HashSet<string>();

        public int Automatic { get; private set; }

        public void Reset() { _failed.Clear(); Automatic = 0; }
        public void RecordFailure(string fileId) { if (!string.IsNullOrEmpty(fileId)) _failed.Add(fileId); }
        public bool CanRetryAutomatically { get { return Automatic < MaxAutomatic; } }
        public void NoteAutomatic() { Automatic++; }

        /// <summary>The version to try after <paramref name="failedFileId"/>, or null when every version has failed already.</summary>
        public MediaVersion Next(IList<MediaVersion> versions, string failedFileId)
        {
            if (versions == null) return null;
            var untried = versions.Where(v => !_failed.Contains(v.FileId) && v.FileId != failedFileId).ToList();
            if (untried.Count == 0) return null;
            var useBitrate = versions.Count > 0 && versions.All(v => (v.BitrateKbps ?? 0) > 0);
            Func<MediaVersion, long> weight = v => useBitrate ? (v.BitrateKbps ?? 0) : v.Size;
            var bad = versions.FirstOrDefault(v => v.FileId == failedFileId);
            if (bad != null)
            {
                var lighter = untried.Where(v => weight(v) < weight(bad)).OrderByDescending(weight).FirstOrDefault();
                if (lighter != null) return lighter;
            }
            return untried.OrderBy(weight).First();
        }
    }
}
