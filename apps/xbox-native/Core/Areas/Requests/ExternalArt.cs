using System;

namespace Tachyon.Core
{
    /// <summary>
    /// Pictures of titles the library doesn't have are TMDB's own addresses. <see cref="Urls.Media"/> adds the sign-in token to
    /// any address, which is right for the server's and wrong for another company's: this leaves those as they are.
    /// </summary>
    public static class ExternalArt
    {
        /// <summary>The address to load: the server's get the token and size, another host's are returned unchanged.</summary>
        public static string Url(string serverUrl, string url, string token, int width)
        {
            if (string.IsNullOrWhiteSpace(url)) return null;
            if (IsExternal(serverUrl, url)) return url;
            return Urls.Media(serverUrl, url, token, width);
        }

        public static bool IsExternal(string serverUrl, string url)
        {
            if (url == null) return false;
            if (!url.StartsWith("http://", StringComparison.OrdinalIgnoreCase) && !url.StartsWith("https://", StringComparison.OrdinalIgnoreCase)) return false;
            if (!Uri.TryCreate(url, UriKind.Absolute, out var u)) return true;
            if (!Uri.TryCreate(serverUrl ?? "", UriKind.Absolute, out var s)) return true;
            return !string.Equals(u.Host, s.Host, StringComparison.OrdinalIgnoreCase) || u.Port != s.Port;
        }
    }
}
