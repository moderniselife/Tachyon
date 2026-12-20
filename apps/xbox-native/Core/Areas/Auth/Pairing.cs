using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json;

namespace Tachyon.Core
{
    /// <summary>A code for a TV to show (POST /auth/pair/start). The secret stays on the TV.</summary>
    public sealed class PairStart
    {
        public string Code { get; set; } = "";
        public string Secret { get; set; } = "";
        public int ExpiresIn { get; set; } = 600;
    }

    /// <summary>The TV asking whether a phone said yes: "pending", or once "approved" with the sign-in made for this TV.</summary>
    public sealed class PairPoll
    {
        public string Status { get; set; } = "pending";
        public LoginResponse Login { get; set; }
    }

    public partial class ApiClient
    {
        /// <summary>The TV: asks the server for a short code to show. Sends no sign-in.</summary>
        public Task<PairStart> PairStartAsync(string baseUrl, CancellationToken ct = default(CancellationToken))
            => PostAsync<PairStart>("/auth/pair/start", new { }, ct, baseUrl);

        /// <summary>The TV: has a phone said yes? Answered once; a 404 (ApiException) means the code ran out.</summary>
        public Task<PairPoll> PairPollAsync(string baseUrl, string code, string secret, CancellationToken ct = default(CancellationToken))
            => GetAsync<PairPoll>("/auth/pair/" + Uri.EscapeDataString(code), new[] { new KeyValuePair<string, string>("secret", secret) }, baseUrl, null, ct);
    }

    public partial class ApiClient
    {
        /// <summary>Does the server offer "Email me a sign-in link" (GET /auth/email)? False when it does not answer.</summary>
        public async Task<bool> EmailEnabledAsync(string baseUrl)
        {
            try
            {
                var r = await GetAsync<Newtonsoft.Json.Linq.JObject>("/auth/email", baseOverride: baseUrl, timeout: ProbeTimeout).ConfigureAwait(false);
                return r != null && (bool?)r["enabled"] == true;
            }
            catch (Exception) { return false; }
        }

        /// <summary>The sign-in relay's address when the server offers email sign-in through one (for a second QR code), else null.</summary>
        public async Task<string> EmailRelayUrlAsync(string baseUrl)
        {
            try
            {
                var r = await GetAsync<Newtonsoft.Json.Linq.JObject>("/auth/email", baseOverride: baseUrl, timeout: ProbeTimeout).ConfigureAwait(false);
                var url = r != null && (bool?)r["enabled"] == true ? (string)r["relayUrl"] : null;
                return string.IsNullOrWhiteSpace(url) ? null : url;
            }
            catch (Exception) { return null; }
        }

        /// <summary>Settings > Email: this account's address (confirmed, or waiting for its link).</summary>
        public Task<MyEmail> MyEmailAsync(CancellationToken ct = default(CancellationToken)) => GetAsync<MyEmail>("/me/email", ct: ct);

        /// <summary>Mails a confirmation link to the address; it counts once the link is opened.</summary>
        public Task<MyEmail> SetMyEmailAsync(string email, CancellationToken ct = default(CancellationToken))
            => PutAsync<MyEmail>("/me/email", new { email = (email ?? "").Trim() }, ct);

        public Task ClearMyEmailAsync() => DeleteAsync("/me/email");

        /// <summary>
        /// Asks the server to mail a sign-in link. <paramref name="pairCode"/> is the code on this TV's screen: opening the link on
        /// a phone then signs this TV in as well. The answer is the same whether or not the address has an account.
        /// </summary>
        public Task PostEmailLinkAsync(string baseUrl, string email, string pairCode, CancellationToken ct = default(CancellationToken))
        {
            var body = new Newtonsoft.Json.Linq.JObject { ["email"] = (email ?? "").Trim() };
            if (!string.IsNullOrEmpty(pairCode)) body["pairCode"] = pairCode;
            return PostAsync<Newtonsoft.Json.Linq.JObject>("/auth/email/link", body, ct, baseUrl);
        }
    }

    /// <summary>GET /me/email.</summary>
    public sealed class MyEmail
    {
        public string Email { get; set; }
        public bool Confirmed { get; set; }
        public string Pending { get; set; }
        public bool SignInEnabled { get; set; }
    }

    /// <summary>
    /// "Sign in with your phone" on the TV's sign-in screen: gets a code, shows it (QR code and letters), and asks every
    /// two seconds whether a phone said yes. The answer is a session the server made for this TV.
    /// </summary>
    public static class PairTv
    {
        /// <summary>What the QR code holds: tachyon://pair?s=&lt;server URL&gt;&amp;c=&lt;code&gt;.</summary>
        /// <summary>The sign-in relay's page for a TV (a phone with no Tachyon app types an email there). The code is after the "#", which no server is sent.</summary>
        public static string RelayLink(string relayUrl, string code)
        {
            var clean = new string(((code ?? "").ToCharArray()).Where(char.IsLetterOrDigit).ToArray()).ToUpperInvariant();
            return (relayUrl ?? "").TrimEnd('/') + "/tv#c=" + clean;
        }

        public static string Link(string server, string code) => "tachyon://pair?s=" + Uri.EscapeDataString(server) + "&c=" + code;

        /// <summary>
        /// Shows codes through <paramref name="onCode"/> (a new one when the last ran out) until a phone approves one.
        /// Throws for anything but a code running out, and when cancelled.
        /// </summary>
        public static async Task<LoginResponse> RunAsync(ApiClient api, string server, Action<string> onCode, CancellationToken ct, TimeSpan? every = null)
        {
            var wait = every ?? TimeSpan.FromSeconds(2);
            while (true)
            {
                ct.ThrowIfCancellationRequested();
                var start = await api.PairStartAsync(server, ct).ConfigureAwait(false);
                onCode(start.Code);
                var ends = DateTime.UtcNow.AddSeconds(Math.Max(5, start.ExpiresIn - 5));
                while (DateTime.UtcNow < ends)
                {
                    await Task.Delay(wait, ct).ConfigureAwait(false);
                    PairPoll r;
                    try { r = await api.PairPollAsync(server, start.Code, start.Secret, ct).ConfigureAwait(false); }
                    catch (ApiException e) when (e.Status == 404) { break; }   // ran out: a new code
                    if (r.Status == "approved" && r.Login != null) return r.Login;
                }
            }
        }
    }
}
