using System;
using Tachyon.Core.Playback;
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
            KUser = "user", KProfiles = "profiles", KEvenOut = "even_out_volume", KSurround = "keep_surround", KAskProfile = "ask_profile_on_launch", KAskStill = "ask_still_watching", KStillN = "still_watching_episodes";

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
                    KeepSurround = ReadChoice(plain.Get(KSurround)),
                    AskProfileOnLaunch = ReadBool(plain.Get(KAskProfile), true),
                    AskStillWatching = ReadBool(plain.Get(KAskStill), true),
                    StillWatchingEpisodes = ReadStillN(plain.Get(KStillN)),
                };
                if (long.TryParse(plain.Get(KAccent), NumberStyles.Integer, CultureInfo.InvariantCulture, out var accent)) s.Accent = accent;
                return s;
            }
        }

        /// <summary>A server picked on the connect screen. One already on the list gets its sign-in back.</summary>
        public void SetServer(string url)
        {
            var list = LoadParked();
            var known = list.Find(p => p.Url == url);
            if (known != null) { list.Remove(known); SaveParked(list); Activate(known); }
            else plain.Set(KServer, url);
            Changed?.Invoke();
        }

        // ---- the list of servers: the one in use sits in the plain keys above, the others are parked here with their own
        // sign-in (token in the secret store), so switching needs no new login ----

        sealed class ParkedRaw
        {
            public string Url { get; set; }
            public string ProfileId { get; set; }
            public string User { get; set; }
            public string Profiles { get; set; }
        }

        /// <summary>A server on the list that is not the one in use.</summary>
        public sealed class KnownServer
        {
            public string Url { get; set; }
            public bool SignedIn { get; set; }
        }

        const string KServers = "servers";
        static string TokenKey(string url) => "token@" + url;

        sealed class ParkedServer
        {
            public string Url, ProfileId, User, Profiles, Token;
        }

        List<ParkedServer> LoadParked()
        {
            var raw = Read<List<ParkedRaw>>(plain.Get(KServers)) ?? new List<ParkedRaw>();
            var list = new List<ParkedServer>();
            foreach (var p in raw) list.Add(new ParkedServer { Url = p.Url, ProfileId = p.ProfileId, User = p.User, Profiles = p.Profiles, Token = secret.Get(TokenKey(p.Url)) });
            return list;
        }

        void SaveParked(List<ParkedServer> list)
        {
            var raw = new List<ParkedRaw>();
            foreach (var p in list)
            {
                raw.Add(new ParkedRaw { Url = p.Url, ProfileId = p.ProfileId, User = p.User, Profiles = p.Profiles });
                if (p.Token != null) secret.Set(TokenKey(p.Url), p.Token);
            }
            if (raw.Count == 0) plain.Remove(KServers); else plain.Set(KServers, TachyonJson.Serialize(raw));
        }

        /// <summary>The other servers this device knows (not the one in use).</summary>
        public IReadOnlyList<KnownServer> OtherServers
        {
            get
            {
                var l = new List<KnownServer>();
                foreach (var p in LoadParked()) l.Add(new KnownServer { Url = p.Url, SignedIn = !string.IsNullOrEmpty(p.Token) });
                return l;
            }
        }

        void ParkCurrent(List<ParkedServer> list)
        {
            var url = plain.Get(KServer);
            if (string.IsNullOrEmpty(url)) return;
            list.RemoveAll(p => p.Url == url);
            list.Add(new ParkedServer { Url = url, ProfileId = plain.Get(KProfile), User = plain.Get(KUser), Profiles = plain.Get(KProfiles), Token = secret.Get(KToken) });
        }

        void Activate(ParkedServer p)
        {
            secret.Remove(KToken); plain.Remove(KServer); plain.Remove(KProfile); plain.Remove(KUser); plain.Remove(KProfiles);
            if (p == null) return;
            plain.Set(KServer, p.Url);
            if (p.Token != null) secret.Set(KToken, p.Token);
            if (p.ProfileId != null) plain.Set(KProfile, p.ProfileId);
            if (p.User != null) plain.Set(KUser, p.User);
            if (p.Profiles != null) plain.Set(KProfiles, p.Profiles);
            secret.Remove(TokenKey(p.Url));
        }

        /// <summary>Switch to a server on the list: the one in use goes on the list with its sign-in, this one's comes back.</summary>
        public void SwitchServer(string url)
        {
            var list = LoadParked();
            var target = list.Find(p => p.Url == url);
            if (target == null) return;
            list.Remove(target);
            ParkCurrent(list);
            SaveParked(list);
            Activate(target);
            Changed?.Invoke();
        }

        /// <summary>"Add a server": the one in use goes on the list and the connect screen opens.</summary>
        public void AddServer()
        {
            var list = LoadParked();
            ParkCurrent(list);
            SaveParked(list);
            Activate(null);
            Changed?.Invoke();
        }

        /// <summary>Removes a server and its sign-in from this device: the one in use, or one on the list. Others keep theirs.</summary>
        public void RemoveServer(string url)
        {
            if (plain.Get(KServer) == url) Activate(null);
            var list = LoadParked();
            list.RemoveAll(p => p.Url == url);
            SaveParked(list);
            secret.Remove(TokenKey(url));
            Changed?.Invoke();
        }

        /// <summary>The account an invite made on a server: the one in use goes on the list, this one is signed in and in use.</summary>
        public void JoinServer(string url, LoginResponse res)
        {
            var list = LoadParked();
            ParkCurrent(list);
            list.RemoveAll(p => p.Url == url);
            SaveParked(list);
            Activate(null);
            plain.Set(KServer, url);
            secret.Set(KToken, res.Token);
            WriteAccount(res);
            Changed?.Invoke();
        }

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
        public void SetKeepSurround(bool? on) { plain.Set(KSurround, on == null ? "auto" : on.Value ? "1" : "0"); Changed?.Invoke(); }
        public void SetAskStillWatching(bool on) { plain.Set(KAskStill, on ? "1" : "0"); Changed?.Invoke(); }
        public void SetStillWatchingEpisodes(int n) { plain.Set(KStillN, StillWatching.Valid(n).ToString(CultureInfo.InvariantCulture)); Changed?.Invoke(); }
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

        /// <summary>"1" and "0" are the person's choice; anything else (never set, "auto") is Automatic.</summary>
        static bool? ReadChoice(string text) => text == "1" ? true : text == "0" ? false : (bool?)null;

        static int ReadStillN(string text) => int.TryParse(text, NumberStyles.Integer, CultureInfo.InvariantCulture, out var n) ? StillWatching.Valid(n) : StillWatching.Default;
        static bool ReadBool(string text, bool fallback) => text == "1" ? true : text == "0" ? false : fallback;
    }
}
