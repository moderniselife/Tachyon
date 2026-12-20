using System;
using System.Collections.Generic;
using System.Text.RegularExpressions;

namespace Tachyon.Core
{
    /// <summary>What GET /auth/invite/{code} says about a usable invite.</summary>
    public sealed class InviteInfo
    {
        public bool Valid { get; set; }
        public string ServerName { get; set; }
    }

    /// <summary>
    /// An invite to a server: https://&lt;landing&gt;/join#s=&lt;server URL&gt;&amp;c=&lt;code&gt;&amp;n=&lt;server name&gt; (the link an admin sends),
    /// or the tachyon://join?s=..&amp;c=..&amp;n=.. the landing page opens the app with.
    /// </summary>
    public sealed class InviteLink
    {
        /// <summary>ONE place to change when the landing domain is settled (see landing/README.md).</summary>
        public const string LandingHost = "join.tachyon.mojolayers.com";

        /// <summary>The server's address to show: host and port only (no scheme, credentials, path or code).</summary>
        public string Address
        {
            get
            {
                var s = Server ?? "";
                var i = s.IndexOf("://", StringComparison.Ordinal);
                if (i >= 0) s = s.Substring(i + 3);
                var end = s.IndexOfAny(new[] { '/', '?', '#' });
                if (end >= 0) s = s.Substring(0, end);
                var at = s.LastIndexOf('@');
                return at >= 0 ? s.Substring(at + 1) : s;
            }
        }

        public string Server { get; private set; }
        public string Code { get; private set; }
        public string Name { get; private set; }

        public static InviteLink Parse(string text)
        {
            var t = (text ?? "").Trim();
            string query;
            if (t.StartsWith("tachyon://join", StringComparison.OrdinalIgnoreCase))
            {
                var q = t.IndexOf('?');
                if (q < 0) return null;
                query = t.Substring(q + 1).Split('#')[0];
            }
            else if (t.StartsWith("https://" + LandingHost + "/", StringComparison.OrdinalIgnoreCase) && t.IndexOf('#') >= 0)
                query = t.Substring(t.IndexOf('#') + 1);
            else return null;

            var map = new Dictionary<string, string>();
            foreach (var kv in query.Split('&'))
            {
                var i = kv.IndexOf('=');
                if (i <= 0) continue;
                map[kv.Substring(0, i)] = Uri.UnescapeDataString(kv.Substring(i + 1).Replace('+', ' '));
            }
            string s, c, n;
            map.TryGetValue("s", out s); map.TryGetValue("c", out c); map.TryGetValue("n", out n);
            var server = (s ?? "").Trim().TrimEnd('/');
            var code = (c ?? "").Trim().ToUpperInvariant();
            if (!Regex.IsMatch(server, "^https?://[^\\s/]+", RegexOptions.IgnoreCase) || !Regex.IsMatch(code, "^[A-Z0-9]{4,32}$")) return null;
            return new InviteLink { Server = server, Code = code, Name = string.IsNullOrWhiteSpace(n) ? "a Tachyon server" : n.Trim() };
        }
    }
}
