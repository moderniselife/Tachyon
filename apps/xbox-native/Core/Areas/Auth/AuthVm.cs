using System;
using System.Collections.Generic;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>The sign-in and first-run setup screen's logic (Android's AuthVm).</summary>
    public sealed class AuthVm : Observable
    {
        readonly ApiClient api;
        readonly SessionStore store;
        bool? needsSetup;
        bool busy, needsCode;
        string error;

        public AuthVm(ApiClient api, SessionStore store)
        {
            this.api = api;
            this.store = store;
        }

        /// <summary>null until the server has answered: true on a new server that needs its first account.</summary>
        public bool? NeedsSetup { get => needsSetup; private set => Set(ref needsSetup, value); }
        public bool Busy { get => busy; private set => Set(ref busy, value); }
        public string Error { get => error; private set => Set(ref error, value); }

        /// <summary>True once the server asked for a two-step code: the screen shows the code field.</summary>
        public bool NeedsCode { get => needsCode; set => Set(ref needsCode, value); }

        public async Task LoadAsync()
        {
            try { NeedsSetup = await api.SetupNeededAsync(); }
            catch (Exception) { NeedsSetup = false; }
        }

        /// <summary>Posters for the screen's backdrop.</summary>
        public Task<List<string>> BackdropAsync(string server) => api.BackdropPostersAsync(server);

        /// <summary>Signs in (or creates the first account). True when it worked and the account is stored.</summary>
        public async Task<bool> SubmitAsync(string username, string password, string code = "")
        {
            if (string.IsNullOrWhiteSpace(username) || string.IsNullOrEmpty(password)) { Error = "Enter a username and password"; return false; }
            if (NeedsCode && string.IsNullOrWhiteSpace(code)) { Error = "Enter the code from your authenticator app"; return false; }
            Busy = true; Error = null;
            try
            {
                var res = NeedsSetup == true
                    ? await api.SetupAsync(username.Trim(), password)
                    : await api.LoginAsync(username.Trim(), password, NeedsCode ? code : null);
                NeedsCode = false;
                store.SetLogin(res);
                return true;
            }
            catch (ApiException e)
            {
                if (e.NeedsTwoFactorCode)
                {
                    // First time: just show the code field. After a code was sent: it was wrong.
                    Error = NeedsCode ? "That code is not right. Codes change every 30 seconds; try the current one." : null;
                    NeedsCode = true;
                }
                else if (e.Status == 429) Error = "Too many attempts. Wait a few minutes and try again.";
                else Error = Friendly.Message(e);
                return false;
            }
            catch (Exception e)
            {
                Error = Friendly.Message(e);
                return false;
            }
            finally { Busy = false; }
        }
    }
}
