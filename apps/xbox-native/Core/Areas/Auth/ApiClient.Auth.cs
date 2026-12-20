using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;

namespace Tachyon.Core
{
    // Sign-in, setup and profiles (ported from Android's ApiClient.kt "auth" and "profile PIN and rating").
    public partial class ApiClient
    {
        /// <summary>How long the connect screen waits for a server to answer.</summary>
        public static readonly TimeSpan ProbeTimeout = TimeSpan.FromSeconds(8);

        /// <summary>Posters for the sign-in screens (public, GET /auth/backdrop): absolute addresses, or none.</summary>
        public async Task<List<string>> BackdropPostersAsync(string baseUrl)
        {
            try
            {
                var res = await GetAsync<BackdropPosters>("/auth/backdrop", baseOverride: baseUrl, timeout: ProbeTimeout).ConfigureAwait(false);
                var root = baseUrl.TrimEnd('/');
                return (res?.Posters ?? new List<string>()).Select(p => root + p + "?w=360").ToList();
            }
            catch (Exception)
            {
                return new List<string>();
            }
        }

        /// <summary>GET /auth/invite/{code} on the inviting server: is the invite usable, and what is the server called. Sends no sign-in.</summary>
        public Task<InviteInfo> InviteInfoAsync(string baseUrl, string code)
            => GetAsync<InviteInfo>("/auth/invite/" + Uri.EscapeDataString(code), baseOverride: baseUrl);

        /// <summary>POST /auth/invite/{code}: the account an invite makes (username and password), signed in.</summary>
        public Task<LoginResponse> InviteSignupAsync(string baseUrl, string code, string username, string password)
            => PostAsync<LoginResponse>("/auth/invite/" + Uri.EscapeDataString(code), new { username, password }, default(System.Threading.CancellationToken), baseUrl);

        /// <summary>True on a brand-new server that has no account yet. With a baseUrl it also checks that a Tachyon server answers there.</summary>
        public async Task<bool> SetupNeededAsync(string baseUrl = null)
        {
            var res = await GetAsync<SetupNeeded>("/auth/setup", baseOverride: baseUrl, timeout: baseUrl == null ? (TimeSpan?)null : ProbeTimeout).ConfigureAwait(false);
            if (res == null) throw new Newtonsoft.Json.JsonException("The server's answer was empty.");
            return res.Needed;
        }

        /// <param name="code">The authenticator or recovery code, for accounts with two-step sign-in.</param>
        public Task<LoginResponse> LoginAsync(string username, string password, string code = null)
        {
            var c = string.IsNullOrWhiteSpace(code) ? null : code.Trim();
            return PostAsync<LoginResponse>("/auth/login", new Credentials { Username = username, Password = password, Code = c });
        }

        /// <summary>Creates the first (admin) account of a new server.</summary>
        public Task<LoginResponse> SetupAsync(string username, string password)
            => PostAsync<LoginResponse>("/auth/setup", new Credentials { Username = username, Password = password });

        public Task<LoginResponse> MeAsync() => GetAsync<LoginResponse>("/auth/me");

        /// <summary>Switch profile: returns a token bound to the profile; a PIN-protected one needs the pin (403 otherwise).</summary>
        public Task<LoginResponse> SelectProfileAsync(string profileId, string pin)
            => PostAsync<LoginResponse>("/auth/profile", new ProfileSelect { ProfileId = profileId, Pin = string.IsNullOrEmpty(pin) ? null : pin });

        /// <summary>POST /profiles: adds a profile to this account; answers with the account's profiles.</summary>
        public Task<LoginResponse> CreateProfileAsync(string name, string maxRating = null)
        {
            var o = new JObject { ["name"] = name };
            if (maxRating != null) o["maxRating"] = maxRating;
            return PostAsync<LoginResponse>("/profiles", o);
        }

        /// <summary>PATCH /profiles/{id}: renames one of this account's profiles (the profile, never the sign-in name).</summary>
        public Task<LoginResponse> RenameProfileAsync(string id, string name)
            => EditProfileAsync(id, new ProfileEdit { Name = name });

        /// <summary>PATCH /profiles/{id}: name, colour and/or icon; only what is set is sent.</summary>
        public Task<LoginResponse> EditProfileAsync(string id, ProfileEdit edit)
        {
            var o = new JObject();
            if (edit.Name != null) o["name"] = edit.Name;
            if (edit.Color != null) o["color"] = edit.Color;
            if (edit.Icon != null) o["icon"] = edit.Icon;
            return PatchAsync<LoginResponse>("/profiles/" + Uri.EscapeDataString(id), o);
        }

        /// <summary>Makes a profile the one the account's apps open in (on = false: ask again); answers with the profiles.</summary>
        public Task<LoginResponse> SetDefaultProfileAsync(string id, bool on)
            => PutAsync<LoginResponse>("/profiles/" + Uri.EscapeDataString(id) + "/default", "{\"default\":" + (on ? "true" : "false") + "}");

        /// <summary>PUT /profiles/{id}/pin. A null pin clears it.</summary>
        public Task SetProfilePinAsync(string profileId, string pin, string currentPin)
            => PutUnitAsync("/profiles/" + Uri.EscapeDataString(profileId) + "/pin", ProfileBodies.Pin(pin, currentPin));

        /// <summary>PUT /profiles/{id}/rating. A null maxRating removes the limit.</summary>
        public Task SetProfileRatingAsync(string profileId, string maxRating)
            => PutUnitAsync("/profiles/" + Uri.EscapeDataString(profileId) + "/rating", ProfileBodies.Rating(maxRating));

        /// <summary>The server answers right now (a proxy's 502/503 while Tachyon restarts counts as down).</summary>
        public async Task<bool> ServerUpAsync()
        {
            try
            {
                await SendAsync(HttpMethod.Get, "/health", null, null, null, TimeSpan.FromSeconds(4), default(CancellationToken)).ConfigureAwait(false);
                return true;
            }
            catch (Exception)
            {
                return false;
            }
        }
    }
}
