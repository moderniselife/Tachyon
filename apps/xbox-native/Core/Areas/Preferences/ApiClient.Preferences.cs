using System.Threading.Tasks;
using Newtonsoft.Json.Linq;

namespace Tachyon.Core
{
    // Account preferences and the server's status (Android's ApiClient.kt "preferences" and status()).
    public partial class ApiClient
    {
        public Task<Preferences> PreferencesAsync() => GetAsync<Preferences>("/preferences");

        /// <summary>Changes only what's given: the subtitle language ("" clears it), always-on subtitles, hiding kids' titles.</summary>
        public Task<Preferences> SetPreferencesAsync(string subtitleLanguage = null, bool? autoSubtitles = null, bool? noKids = null)
        {
            var o = new JObject();
            if (noKids != null) o["noKids"] = noKids.Value;
            if (subtitleLanguage != null) o["subtitleLanguage"] = subtitleLanguage;
            if (autoSubtitles != null) o["autoSubtitles"] = autoSubtitles.Value;
            return PutAsync<Preferences>("/preferences", o);
        }

        public Task<ServerStatus> StatusAsync() => GetAsync<ServerStatus>("/status");
    }
}
