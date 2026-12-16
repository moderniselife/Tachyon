namespace Tachyon.Core
{
    /// <summary>
    /// A place that keeps small strings between runs. The app gives the sign-in token a locked-down one
    /// (the Windows password vault) and everything else a plain one (local settings); tests use memory.
    /// </summary>
    public interface IKeyValueStore
    {
        /// <summary>The value, or null when there is none.</summary>
        string Get(string key);
        void Set(string key, string value);
        void Remove(string key);
    }

    /// <summary>A store that lives only in memory (tests, previews).</summary>
    public sealed class MemoryKeyValueStore : IKeyValueStore
    {
        readonly System.Collections.Generic.Dictionary<string, string> values = new System.Collections.Generic.Dictionary<string, string>();

        public string Get(string key) => values.TryGetValue(key, out var v) ? v : null;
        public void Set(string key, string value) { if (value == null) values.Remove(key); else values[key] = value; }
        public void Remove(string key) => values.Remove(key);
    }
}
