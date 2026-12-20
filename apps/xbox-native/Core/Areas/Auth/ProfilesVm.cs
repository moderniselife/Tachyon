using System;
using System.Linq;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>Adding a profile and choosing which one the apps open in (the actions on Android's ProfileGate).</summary>
    public sealed class ProfilesVm : Observable
    {
        readonly ApiClient api;
        readonly SessionStore store;
        string error;

        public ProfilesVm(ApiClient api, SessionStore store)
        {
            this.api = api;
            this.store = store;
        }

        public string Error { get => error; set => Set(ref error, value); }

        /// <summary>Adds a profile; answers with it (so the screen can open it), or null when it failed.</summary>
        public async Task<Profile> AddAsync(string name, string maxRating)
        {
            Error = null;
            var trimmed = (name ?? "").Trim();
            if (trimmed.Length == 0) { Error = "Give the profile a name."; return null; }
            try
            {
                var res = await api.CreateProfileAsync(trimmed, maxRating);
                store.RefreshAccount(res);
                return res.Profiles.FirstOrDefault(p => p.Name == trimmed);
            }
            catch (Exception e)
            {
                Error = Friendly.Message(e);
                return null;
            }
        }

        /// <summary>Edit profile: renames one (only its name). True when it worked; otherwise <see cref="Error"/> says why.</summary>
        public Task<bool> RenameAsync(string id, string name) => EditAsync(id, new ProfileEdit { Name = name });

        /// <summary>Edit profile: name, colour and/or icon (null = unchanged). True when it worked; otherwise <see cref="Error"/> says why.</summary>
        public async Task<bool> EditAsync(string id, ProfileEdit edit)
        {
            Error = null;
            if (edit.Name != null)
            {
                edit.Name = edit.Name.Trim();
                if (edit.Name.Length == 0) { Error = "Give the profile a name."; return false; }
            }
            try
            {
                store.RefreshAccount(await api.EditProfileAsync(id, edit));
                return true;
            }
            catch (Exception e)
            {
                Error = Friendly.Message(e);
                return false;
            }
        }

        /// <summary>Makes a profile the one Tachyon opens in; null goes back to asking each time.</summary>
        public async Task SetDefaultAsync(string id)
        {
            Error = null;
            try
            {
                LoginResponse res;
                if (id != null) res = await api.SetDefaultProfileAsync(id, true);
                else
                {
                    var current = store.Current.Profiles.FirstOrDefault(p => p.IsDefault)?.Id;
                    if (current == null) return;
                    res = await api.SetDefaultProfileAsync(current, false);
                }
                if (res != null) store.RefreshAccount(res);
            }
            catch (Exception e)
            {
                Error = Friendly.Message(e);
            }
        }
    }
}
