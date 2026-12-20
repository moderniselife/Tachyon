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

        const string ListKey = "servers";

        /// <summary>Every server this console knows (the one in use too), including the one from before the list existed.</summary>
        public static System.Collections.Generic.List<string> Known
        {
            get
            {
                var list = new System.Collections.Generic.List<string>();
                if (ApplicationData.Current.LocalSettings.Values[ListKey] is string raw)
                    foreach (var s in raw.Split('\n')) if (s.Length > 0 && !list.Contains(s)) list.Add(s);
                var cur = Url;
                if (!string.IsNullOrEmpty(cur) && !list.Contains(cur)) list.Add(cur);
                return list;
            }
        }

        /// <summary>Makes a server the one in use and puts it on the list.</summary>
        public static void Use(string server)
        {
            var list = Known;
            if (!list.Contains(server)) list.Add(server);
            ApplicationData.Current.LocalSettings.Values[ListKey] = string.Join("\n", list);
            Url = server;
        }

        /// <summary>Takes a server off the list. The web view keeps each server's sign-in per address; the caller clears it.</summary>
        public static void Forget(string server)
        {
            var list = Known;
            list.Remove(server);
            ApplicationData.Current.LocalSettings.Values[ListKey] = string.Join("\n", list);
            if (Url == server) Url = null;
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
