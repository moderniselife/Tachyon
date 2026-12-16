using Tachyon.Core;
using Windows.Storage;

namespace Tachyon.XboxNative.Services
{
    /// <summary>The ordinary settings (server address, account, profile, choices) in the app's local settings.</summary>
    public sealed class LocalSettingsStore : IKeyValueStore
    {
        const string Container = "tachyon";

        static ApplicationDataContainer Values
            => ApplicationData.Current.LocalSettings.CreateContainer(Container, ApplicationDataCreateDisposition.Always);

        public string Get(string key) => Values.Values.TryGetValue(key, out var v) ? v as string : null;

        public void Set(string key, string value)
        {
            if (value == null) Remove(key); else Values.Values[key] = value;
        }

        public void Remove(string key) => Values.Values.Remove(key);
    }
}
