using System;
using System.Collections.Generic;
using System.Globalization;

namespace Tachyon.Core
{
    /// <summary>
    /// Keeps the server address, the sign-in token, the account and chosen profile, and this device's choices
    /// (ported from Android's SettingsStore). The token goes to the secret store, the rest to the plain one.
    /// </summary>
    public sealed class SessionStore
    {
        const string KServer = "server", KToken = "token", KProfile = "profile", KAccent = "accent",
            KUser = "user", KProfiles = "profiles", KEvenOut = "even_out_volume", KAskProfile = "ask_profile_on_launch";

        readonly IKeyValueStore plain;
        readonly IKeyValueStore secret;

        public SessionStore(IKeyValueStore plain, IKeyValueStore secret)
        {
            this.plain = plain ?? throw new ArgumentNullException(nameof(plain));
            this.secret = secret ?? throw new ArgumentNullException(nameof(secret));
        }

        /// <summary>Raised after anything was stored or cleared. May arrive on any thread.</summary>
        public event Action Changed;

        public AppSettings Current
        {
            get
            {
                var s = new AppSettings
                {
                    ServerUrl = plain.Get(KServer),
                    Token = secret.Get(KToken),
                    ProfileId = plain.Get(KProfile),
                    User = Read<User>(plain.Get(KUser)),
                    Profiles = Read<List<Profile>>(plain.Get(KProfiles)) ?? new List<Profile>(),
                    EvenOutVolume = ReadBool(plain.Get(KEvenOut), true),
                    AskProfileOnLaunch = ReadBool(plain.Get(KAskProfile), true),
                };
                if (long.TryParse(plain.Get(KAccent), NumberStyles.Integer, CultureInfo.InvariantCulture, out var accent)) s.Accent = accent;
                return s;
            }
        }

        public void SetServer(string url) { plain.Set(KServer, url); Changed?.Invoke(); }

        /// <summary>A sign-in: keeps the token and account, and forgets any earlier profile choice.</summary>
        public void SetLogin(LoginResponse res)
        {
            secret.Set(KToken, res.Token);
            WriteAccount(res);
            plain.Remove(KProfile);
            Changed?.Invoke();
        }

        /// <summary>POST /auth/profile result: the profile-bound token replaces the stored one.</summary>
        public void SetProfileSession(LoginResponse res, string profileId)
        {
            secret.Set(KToken, res.Token);
            WriteAccount(res);
            plain.Set(KProfile, profileId);
            Changed?.Invoke();
        }

        public void RefreshAccount(LoginResponse res) { WriteAccount(res); Changed?.Invoke(); }

        public void SetProfile(string id) { plain.Set(KProfile, id); Changed?.Invoke(); }
        public void SetAccent(long argb) { plain.Set(KAccent, argb.ToString(CultureInfo.InvariantCulture)); Changed?.Invoke(); }
        public void SetEvenOutVolume(bool on) { plain.Set(KEvenOut, on ? "1" : "0"); Changed?.Invoke(); }
        public void SetAskProfileOnLaunch(bool on) { plain.Set(KAskProfile, on ? "1" : "0"); Changed?.Invoke(); }

        /// <summary>Signs out but remembers the server.</summary>
        public void SignOut()
        {
            secret.Remove(KToken);
            plain.Remove(KProfile); plain.Remove(KUser); plain.Remove(KProfiles);
            Changed?.Invoke();
        }

        /// <summary>Signs out and forgets the server too.</summary>
        public void ClearServer()
        {
            secret.Remove(KToken);
            plain.Remove(KServer); plain.Remove(KProfile); plain.Remove(KUser); plain.Remove(KProfiles);
            Changed?.Invoke();
        }

        void WriteAccount(LoginResponse res)
        {
            plain.Set(KUser, TachyonJson.Serialize(res.User));
            plain.Set(KProfiles, TachyonJson.Serialize(res.Profiles));
        }

        static T Read<T>(string text) where T : class
        {
            if (string.IsNullOrEmpty(text)) return null;
            try { return TachyonJson.Deserialize<T>(text); } catch (Exception) { return null; }
        }

        static bool ReadBool(string text, bool fallback) => text == "1" ? true : text == "0" ? false : fallback;
    }
}
