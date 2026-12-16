using System;
using System.Collections.Generic;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>
    /// Cursor paging for the library grids (Pager in Android's Logic.kt): keeps going to the last page, ignores
    /// a load that is already running, and drops the answer of a load that a <see cref="Reset"/> overtook.
    /// </summary>
    public sealed class CursorPager<T>
    {
        readonly Func<string, Task<Page<T>>> fetch;
        int version;

        public CursorPager(Func<string, Task<Page<T>>> fetch) => this.fetch = fetch ?? throw new ArgumentNullException(nameof(fetch));

        public List<T> Items { get; } = new List<T>();
        public string Cursor { get; private set; }
        public bool Done { get; private set; }
        public bool Loading { get; private set; }

        /// <summary>Starts again from the first page. A load still running is forgotten.</summary>
        public void Reset()
        {
            version++;
            Items.Clear();
            Cursor = null;
            Done = false;
            Loading = false;
        }

        /// <summary>
        /// Loads the next page. Answers the items it added, or null when nothing was loaded (already loading,
        /// already at the end, or a reset happened meanwhile). A failed load throws and can be tried again.
        /// </summary>
        public async Task<List<T>> LoadMoreAsync()
        {
            if (Loading || Done) return null;
            Loading = true;
            var mine = version;
            try
            {
                var page = await fetch(Cursor);
                if (mine != version) return null;
                var added = page?.Items ?? new List<T>();
                Items.AddRange(added);
                Cursor = page?.NextCursor;
                Done = string.IsNullOrEmpty(Cursor);
                return added;
            }
            catch (Exception) when (mine != version)
            {
                return null; // the load was forgotten by a reset: its failure is nobody's business now
            }
            finally
            {
                if (mine == version) Loading = false;
            }
        }
    }
}
