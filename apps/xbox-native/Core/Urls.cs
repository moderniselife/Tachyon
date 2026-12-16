using System;
using System.Text.RegularExpressions;

namespace Tachyon.Core
{
    public static class Urls
    {
        public const int DefaultPort = 8790;

        static readonly Regex HasPort = new Regex(@"^[a-z]+://(\[[^\]]+\]|[^/:]+):\d+", RegexOptions.Compiled);
        static readonly Regex HasWidth = new Regex(@"[?&]w=", RegexOptions.Compiled);
        static readonly Regex HasToken = new Regex(@"[?&]token=", RegexOptions.Compiled);

        /// <summary>
        /// "192.168.1.5" becomes "http://192.168.1.5:8790"; an explicit scheme or port is kept;
        /// paths and trailing slashes are dropped. Null when it isn't an address.
        /// </summary>
        public static string NormalizeServer(string input)
        {
            var s = (input ?? "").Trim();
            if (s.Length == 0) return null;
            if (!s.Contains("://")) s = "http://" + s;
            if (!Uri.TryCreate(s, UriKind.Absolute, out var uri)) return null;
            if (uri.Scheme != "http" && uri.Scheme != "https") return null;
            if (string.IsNullOrEmpty(uri.Host)) return null;
            var hasPort = HasPort.IsMatch(s.ToLowerInvariant());
            var host = uri.Host;
            if (host.Contains(":") && !host.StartsWith("[")) host = "[" + host + "]";
            if (hasPort) return uri.Scheme + "://" + host + ":" + uri.Port;
            if (uri.Scheme == "https") return "https://" + host;
            return "http://" + host + ":" + DefaultPort;
        }

        /// <summary>Resolves an API-relative address against the server and adds the token and image width.</summary>
        public static string Media(string baseUrl, string url, string token, int? width = null)
        {
            if (string.IsNullOrWhiteSpace(url)) return null;
            var abs = url.StartsWith("http://", StringComparison.Ordinal) || url.StartsWith("https://", StringComparison.Ordinal)
                ? url
                : (baseUrl ?? "").TrimEnd('/') + (url.StartsWith("/") ? url : "/" + url);
            if (!Uri.TryCreate(abs, UriKind.Absolute, out var parsed)) return abs;
            var extra = "";
            // The sign-in token belongs to the person's own server: never send it to another host (an image CDN, a trailer thumbnail...).
            var ownHost = SameServer(baseUrl, parsed);
            if (width != null && parsed.AbsolutePath.Contains("/art/") && !HasWidth.IsMatch(parsed.Query))
                extra += "w=" + width.Value;
            if (ownHost && !string.IsNullOrEmpty(token) && !HasToken.IsMatch(parsed.Query))
                extra += (extra.Length > 0 ? "&" : "") + "token=" + Uri.EscapeDataString(token);
            if (extra.Length == 0) return abs;
            var hash = abs.IndexOf('#');
            var tail = "";
            if (hash >= 0) { tail = abs.Substring(hash); abs = abs.Substring(0, hash); }
            return abs + (abs.Contains("?") ? "&" : "?") + extra + tail;
        }

        /// <summary>True when the address is on the same host and port as the server (so the token may go with it).</summary>
        static bool SameServer(string baseUrl, Uri url)
        {
            if (!Uri.TryCreate((baseUrl ?? "").Trim(), UriKind.Absolute, out var server)) return false;
            return string.Equals(server.Host, url.Host, StringComparison.OrdinalIgnoreCase) && server.Port == url.Port;
        }
    }
}
