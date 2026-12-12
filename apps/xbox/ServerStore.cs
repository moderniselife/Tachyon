using System;
using Windows.Storage;

namespace Tachyon.Xbox
{
    /// <summary>The Tachyon server this console talks to, kept in ApplicationData.</summary>
    static class ServerStore
    {
        const string Key = "server";

        public static string Url
        {
            get => ApplicationData.Current.LocalSettings.Values[Key] as string;
            set
            {
                if (value == null) ApplicationData.Current.LocalSettings.Values.Remove(Key);
                else ApplicationData.Current.LocalSettings.Values[Key] = value;
            }
        }

        /// <summary>"192.168.1.20" becomes "http://192.168.1.20:8790"; an explicit scheme or port is kept.</summary>
        public static string Normalize(string input)
        {
            var s = (input ?? "").Trim();
            if (s.Length == 0) return null;
            if (!s.Contains("://")) s = "http://" + s;
            if (!Uri.TryCreate(s, UriKind.Absolute, out var u) || (u.Scheme != "http" && u.Scheme != "https")) return null;
            var explicitPort = !u.IsDefaultPort || System.Text.RegularExpressions.Regex.IsMatch(s, @"^[a-z]+://(\[[^\]]+\]|[^/:]+):\d+", System.Text.RegularExpressions.RegexOptions.IgnoreCase);
            var host = u.Host;
            if (explicitPort) return $"{u.Scheme}://{host}:{u.Port}";
            return u.Scheme == "https" ? $"https://{host}" : $"http://{host}:8790";
        }

        /// <summary>Running on an Xbox (the same package also installs on Windows PCs).</summary>
        public static bool IsXbox => Windows.System.Profile.AnalyticsInfo.VersionInfo.DeviceFamily == "Windows.Xbox";

        /// <summary>The page the web view opens: on Xbox the TV layout, forced with ?tv=1; on a PC the
        /// normal one, for a mouse and keyboard.</summary>
        public static Uri StartUri(string server) => new Uri(server.TrimEnd('/') + (IsXbox ? "/?tv=1" : "/"));
    }
}
