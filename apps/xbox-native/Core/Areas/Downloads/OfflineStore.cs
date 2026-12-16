using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace Tachyon.Core
{
    /// <summary>
    /// The downloads kept on this device and the progress waiting to be sent, as one JSON file in <see cref="Dir"/>
    /// next to the videos. Everything works with no network: this is what the offline screens read.
    /// </summary>
    public sealed class OfflineStore
    {
        readonly string indexPath;
        readonly object gate = new object();
        OfflineIndex index;

        public OfflineStore(string dir)
        {
            Dir = dir ?? throw new ArgumentNullException(nameof(dir));
            Directory.CreateDirectory(dir);
            indexPath = Path.Combine(dir, "index.json");
            index = Load();
        }

        public string Dir { get; }

        /// <summary>Raised (on whatever thread made the change) after any change.</summary>
        public event Action Changed;

        OfflineIndex Load()
        {
            try { return TachyonJson.Deserialize<OfflineIndex>(File.ReadAllText(indexPath)) ?? new OfflineIndex(); }
            catch (Exception) { return new OfflineIndex(); }
        }

        void Save()
        {
            var tmp = indexPath + ".tmp";
            File.WriteAllText(tmp, TachyonJson.Serialize(index));
            if (File.Exists(indexPath)) File.Delete(indexPath);
            File.Move(tmp, indexPath);
        }

        void Update(Action change)
        {
            lock (gate) { change(); Save(); }
            Changed?.Invoke();
        }

        /// <summary>A copy of every download (so a screen can read while a copy writes).</summary>
        public List<OfflineItem> Items() { lock (gate) return index.Items.Select(i => i.Clone()).ToList(); }

        public List<PendingProgress> Pending() { lock (gate) return index.Pending.ToList(); }

        public OfflineItem Get(string jobId) { lock (gate) return index.Items.FirstOrDefault(i => i.JobId == jobId)?.Clone(); }

        /// <summary>The download of this title that is not a failed one (so a button can say "Downloaded").</summary>
        public OfflineItem ForTitle(string titleId) { lock (gate) return index.Items.FirstOrDefault(i => i.TitleId == titleId && !i.Failed)?.Clone(); }

        public string PathOf(string fileName) => Path.Combine(Dir, fileName);

        /// <summary>The finished video's full path, or null when it is not (or no longer) on the device.</summary>
        public string FileOf(OfflineItem item)
        {
            if (item == null || item.File == null) return null;
            var p = PathOf(item.File);
            return File.Exists(p) ? p : null;
        }

        public void Put(OfflineItem item) => Update(() =>
        {
            index.Items.RemoveAll(i => i.JobId == item.JobId);
            index.Items.Add(item);
        });

        public void Patch(string jobId, Action<OfflineItem> change) => Update(() =>
        {
            var i = index.Items.FirstOrDefault(x => x.JobId == jobId);
            if (i != null) change(i);
        });

        /// <summary>Forgets a download and deletes every file of it.</summary>
        public void Remove(string jobId)
        {
            Update(() => index.Items.RemoveAll(i => i.JobId == jobId));
            try
            {
                foreach (var f in Directory.GetFiles(Dir).Where(f => DownloadLogic.BelongsTo(jobId, Path.GetFileName(f))))
                {
                    try { File.Delete(f); } catch (IOException) { /* still being written: the copy is cancelled first, a leftover is harmless */ }
                }
            }
            catch (IOException) { }
        }

        /// <summary>A watch at <paramref name="positionMs"/> of <paramref name="titleId"/> at <paramref name="at"/>; the latest report per title is the one kept.</summary>
        public void RecordProgress(string titleId, long positionMs, bool played, DateTime at) => Update(() =>
        {
            var pos = played ? 0 : Math.Max(0, positionMs);
            foreach (var i in index.Items.Where(x => x.TitleId == titleId)) { i.PositionMs = pos; i.Played = played; }
            index.Pending.RemoveAll(p => p.TitleId == titleId);
            index.Pending.Add(new PendingProgress { TitleId = titleId, PositionMs = pos, Played = played, At = at.ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm:ss.fff'Z'", System.Globalization.CultureInfo.InvariantCulture) });
        });

        public void Ack(PendingProgress p) => Update(() => index.Pending.RemoveAll(x => x.TitleId == p.TitleId && x.At == p.At));
    }
}
