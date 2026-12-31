using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>
    /// Settings (SettingsVm in Android's Vms.kt): the profile's subtitle choices and "grown-ups only" (kept on the server),
    /// this device's volume and "who's watching" choices, the account, Discord linking and the server's status.
    /// </summary>
    public sealed class SettingsVm : Observable
    {
        /// <summary>How often the screen asks whether the code was used, and for how long (the code works for ten minutes).</summary>
        public const int WatchEveryMs = 4000;
        public const int WatchTimes = 150;

        /// <summary>The subtitle languages offered (the same list as Android's).</summary>
        public static readonly (string Code, string Name)[] SubtitleLanguages =
        {
            ("en", "English"), ("es", "Spanish"), ("fr", "French"), ("de", "German"), ("it", "Italian"), ("pt", "Portuguese"),
            ("nl", "Dutch"), ("sv", "Swedish"), ("ru", "Russian"), ("ja", "Japanese"), ("ko", "Korean"), ("zh", "Chinese"),
        };

        readonly ApiClient api;
        readonly SessionStore store;
        readonly Func<int, CancellationToken, Task> delay;
        CancellationTokenSource watch;
        Preferences prefs;
        ServerStatus status;
        string statusError, message, discordError;
        bool statusLoading = true;
        DiscordStatus discord;
        DiscordCode code;
        IReadOnlyList<HideRow> hideRows = new List<HideRow>();
        bool hideSaving;
        string hideError;
        MyEmail myEmail;
        string emailNote;
        bool emailBusy, emailEditing;

        public SettingsVm(ApiClient api, SessionStore store, Func<int, CancellationToken, Task> delay = null)
        {
            this.api = api;
            this.store = store;
            this.delay = delay ?? ((ms, ct) => Task.Delay(ms, ct));
        }

        /// <summary>The subtitle language, always-on subtitles and grown-ups only; null until the server has answered.</summary>
        public Preferences Prefs { get => prefs; private set => Set(ref prefs, value); }
        public ServerStatus Status { get => status; private set => Set(ref status, value); }
        public string StatusError { get => statusError; private set => Set(ref statusError, value); }
        public bool StatusLoading { get => statusLoading; private set => Set(ref statusLoading, value); }
        /// <summary>A line to show under "When Tachyon opens" or after a change that didn't save.</summary>
        public string Message { get => message; set => Set(ref message, value); }
        /// <summary>Null when the server has no Discord linking (an older one): the section is left out.</summary>
        public DiscordStatus Discord { get => discord; private set => Set(ref discord, value); }
        /// <summary>The code being shown while someone links.</summary>
        public DiscordCode Code { get => code; private set => Set(ref code, value); }
        public string DiscordError { get => discordError; private set => Set(ref discordError, value); }

        /// <summary>Every category this profile may hide, and which it has (Settings > Hide categories); empty until the server answers.</summary>
        public IReadOnlyList<HideRow> HideRows { get => hideRows; private set => Set(ref hideRows, value); }
        public bool HideSaving { get => hideSaving; private set => Set(ref hideSaving, value); }
        public string HideError { get => hideError; private set => Set(ref hideError, value); }

        /// <summary>Reads what this profile may hide and has hidden; the screen calls it after <see cref="StartAsync"/>.</summary>
        public async Task LoadHideAsync()
        {
            try { HideRows = await api.HiddenCategoriesAsync().ConfigureAwait(false); } catch (Exception e) { HideError = Friendly.Message(e); }
        }

        /// <summary>Hiding part of a category: where in its tree the screen is (outermost first), empty when closed.</summary>
        public List<KeyValuePair<string, string>> HideTrail { get; } = new List<KeyValuePair<string, string>>();
        public IReadOnlyList<TreeNode> HideLevel { get => hideLevel; private set => Set(ref hideLevel, value); }
        IReadOnlyList<TreeNode> hideLevel = new List<TreeNode>();
        int hideGeneration;

        /// <summary>Goes into a category's sub-categories (or one level deeper).</summary>
        public Task OpenHideAsync(string id, string name)
        {
            HideTrail.Add(new KeyValuePair<string, string>(id, name));
            return LoadHideLevelAsync();
        }

        /// <summary>Back up to a depth (0 closes it).</summary>
        public Task HideToAsync(int depth)
        {
            while (HideTrail.Count > depth) HideTrail.RemoveAt(HideTrail.Count - 1);
            return LoadHideLevelAsync();
        }

        async Task LoadHideLevelAsync()
        {
            var mine = ++hideGeneration;
            if (HideTrail.Count == 0) { HideLevel = new List<TreeNode>(); return; }
            try
            {
                var all = new List<TreeNode>();
                string cursor = null;
                do
                {
                    var l = await api.CategoryTreeAsync(HideTrail[HideTrail.Count - 1].Key, "all", cursor, 200).ConfigureAwait(false);
                    all.AddRange(l.Items);
                    cursor = l.NextCursor;
                } while (cursor != null && all.Count < 1000);
                if (mine == hideGeneration) HideLevel = all;
            }
            catch (Exception e) { if (mine == hideGeneration) { HideError = Friendly.Message(e); HideLevel = new List<TreeNode>(); } }
        }

        public Task ToggleHiddenAsync(string id) => SaveHiddenAsync(CategoryPills.Toggled(HideRows.Where(r => r.Hidden).Select(r => r.Id), id));

        public Task ShowEverythingAsync() => SaveHiddenAsync(new List<string>());

        async Task SaveHiddenAsync(List<string> ids)
        {
            if (HideSaving) return;
            HideSaving = true; HideError = null;
            try
            {
                HideRows = await api.SetHiddenCategoriesAsync(ids).ConfigureAwait(false);
                CategoryPills.HiddenChanged();
                if (HideTrail.Count > 0) await LoadHideLevelAsync().ConfigureAwait(false);
            }
            catch (Exception e) { HideError = Friendly.Message(e); }
            HideSaving = false;
        }

        // ---- Email ----

        /// <summary>Null until loaded (or when the server has no email addresses: the section is left out).</summary>
        public MyEmail Email { get => myEmail; private set => Set(ref myEmail, value); }
        public string EmailNote { get => emailNote; private set => Set(ref emailNote, value); }
        public bool EmailBusy { get => emailBusy; private set => Set(ref emailBusy, value); }
        public bool EmailEditing { get => emailEditing; set => Set(ref emailEditing, value); }

        public async Task LoadEmailAsync()
        {
            try { Email = await api.MyEmailAsync().ConfigureAwait(false); } catch (Exception) { /* no Email section */ }
        }

        /// <summary>Mails a confirmation link; the address is not used until it is opened.</summary>
        public async Task SaveEmailAsync(string address)
        {
            if (EmailBusy) return;
            if (string.IsNullOrWhiteSpace(address) || !address.Contains("@")) { EmailNote = "Type your email address."; return; }
            EmailBusy = true; EmailNote = null;
            try
            {
                var r = await api.SetMyEmailAsync(address).ConfigureAwait(false);
                Email = r; EmailEditing = false;
                EmailNote = "We sent a link to " + (r?.Pending ?? "that address") + ". Open it to confirm; until then it is not used.";
            }
            catch (Exception e) { EmailNote = Friendly.Message(e); }
            EmailBusy = false;
        }

        public async Task RemoveEmailAsync()
        {
            if (EmailBusy) return;
            EmailBusy = true; EmailNote = null;
            try { await api.ClearMyEmailAsync().ConfigureAwait(false); await LoadEmailAsync().ConfigureAwait(false); }
            catch (Exception e) { EmailNote = Friendly.Message(e); }
            EmailBusy = false;
        }

        public string SubtitleLanguage => Prefs?.SubtitleLanguage ?? "";

        // ---- AI dubbing ----

        /// <summary>What this profile can be dubbed into; null (the section is left out) when the server has dubbing off, an older server, or a children's profile it is kept from.</summary>
        public DubLanguages Dub { get => dub; private set => Set(ref dub, value); }
        DubLanguages dub;

        /// <summary>Asks the server whether dubbing is on and into what; the screen calls it after <see cref="StartAsync"/>.</summary>
        public async Task LoadDubAsync()
        {
            try
            {
                var ai = await api.AiStatusAsync().ConfigureAwait(false);
                var langs = ai != null && ai.Features != null && ai.Features.Dubbing ? await api.DubLanguagesAsync().ConfigureAwait(false) : null;
                Dub = DubLogic.Offered(ai, langs) ? langs : null;
            }
            catch (Exception) { Dub = null; }
        }

        /// <summary>The language tag films are dubbed into for this profile; "" for none.</summary>
        public string DubLanguage => Prefs?.DubLanguage ?? "";
        public string DubMix => DubLogic.MixOrDefault(Prefs?.DubMix);

        /// <summary>The default dub language for this profile ("" for none); the player's Audio menu can still pick another.</summary>
        public Task SetDubLanguageAsync(string code) => SaveAsync(() => string.IsNullOrEmpty(code) ? api.SetDubPreferencesAsync(clearLanguage: true) : api.SetDubPreferencesAsync(language: code));

        public Task SetDubMixAsync(string mix) => SaveAsync(() => api.SetDubPreferencesAsync(mix: DubLogic.MixOrDefault(mix)));

        public async Task StartAsync()
        {
            // one after the other: the choices matter most, and each is a small request
            await LoadPrefsAsync().ConfigureAwait(false);
            await LoadDiscordAsync().ConfigureAwait(false);
            await LoadStatusAsync().ConfigureAwait(false);
        }

        async Task LoadStatusAsync()
        {
            StatusLoading = true; StatusError = null;
            try { Status = await api.StatusAsync().ConfigureAwait(false); }
            catch (Exception e) { StatusError = Friendly.Message(e); }
            StatusLoading = false;
        }

        async Task LoadPrefsAsync()
        {
            try { Prefs = await api.PreferencesAsync().ConfigureAwait(false); } catch (Exception) { /* the rows stay off */ }
        }

        async Task LoadDiscordAsync()
        {
            try { Discord = await api.DiscordStatusAsync().ConfigureAwait(false); } catch (Exception) { /* no Discord section */ }
        }

        // ---- kept on the server, for this profile ----

        public Task SetSubtitleLanguageAsync(string language) => SaveAsync(() => api.SetPreferencesAsync(subtitleLanguage: language ?? ""));

        /// <summary>Always-on subtitles need a language first.</summary>
        public Task SetAutoSubtitlesAsync(bool on) => string.IsNullOrEmpty(SubtitleLanguage) ? Task.CompletedTask : SaveAsync(() => api.SetPreferencesAsync(autoSubtitles: on));

        public Task SetNoKidsAsync(bool on) => SaveAsync(() => api.SetPreferencesAsync(noKids: on));

        async Task SaveAsync(Func<Task<Preferences>> save)
        {
            if (Prefs == null) return;
            try { Prefs = await save().ConfigureAwait(false) ?? Prefs; Message = null; }
            catch (Exception e) { Message = Friendly.Message(e); }
        }

        /// <summary>Edit profile: renames one of the account's profiles (not the sign-in name).</summary>
        public Task RenameProfileAsync(string id, string name) => EditProfileAsync(id, new ProfileEdit { Name = name });

        /// <summary>Edit profile: name, colour and/or icon (null = unchanged).</summary>
        public async Task EditProfileAsync(string id, ProfileEdit edit)
        {
            Message = null;
            try
            {
                if (edit.Name != null) edit.Name = edit.Name.Trim();
                store.RefreshAccount(await api.EditProfileAsync(id, edit).ConfigureAwait(false));
                Message = edit.Name != null ? "Renamed to " + edit.Name : "Saved";
            }
            catch (Exception e) { Message = Friendly.Message(e); }
        }

        // ---- kept on this device ----

        public void SetEvenOutVolume(bool on) => store.SetEvenOutVolume(on);
        public void SetKeepSurround(bool? on) => store.SetKeepSurround(on);
        public void SetAskStillWatching(bool on) => store.SetAskStillWatching(on);
        public void SetStillWatchingEpisodes(int n) => store.SetStillWatchingEpisodes(n);

        /// <summary>
        /// "When Tachyon opens": "ask" (who's watching, each start), "last" (the profile used last), or a profile's id (the
        /// account's default, for every app). <paramref name="currentDefault"/> is today's default, which "ask" and "last" end.
        /// </summary>
        public async Task OpensInAsync(string choice, string currentDefault)
        {
            Message = null;
            try
            {
                if (choice == "ask" || choice == "last")
                {
                    store.SetAskProfileOnLaunch(choice == "ask");
                    if (currentDefault != null) store.RefreshAccount(await api.SetDefaultProfileAsync(currentDefault, false).ConfigureAwait(false));
                }
                else
                {
                    var res = await api.SetDefaultProfileAsync(choice, true).ConfigureAwait(false);
                    store.RefreshAccount(res);
                    if (res.Profiles.FirstOrDefault(p => p.Id == choice)?.HasPin == true) Message = "That profile has a PIN, so Tachyon still asks for it.";
                }
            }
            catch (Exception e) { Message = Friendly.Message(e); }
        }

        /// <summary>Today's choice: a profile's id, "ask" or "last".</summary>
        public static string OpensIn(AppSettings s)
        {
            var def = s.Profiles.FirstOrDefault(p => p.IsDefault);
            return def?.Id ?? (s.AskProfileOnLaunch ? "ask" : "last");
        }

        public void SignOut() => store.SignOut();

        /// <summary>Signs out and forgets the server (the next screen asks for an address).</summary>
        public void ChangeServer() => store.AddServer();

        // ---- Discord ----

        /// <summary>Gets a code and watches for it being used for ten minutes, then takes it away.</summary>
        public async Task LinkDiscordAsync()
        {
            DiscordError = null;
            DiscordCode made;
            try { made = await api.DiscordCodeAsync().ConfigureAwait(false); }
            catch (Exception) { DiscordError = "Couldn't get a code. Try again."; return; }
            if (made == null || string.IsNullOrEmpty(made.Code)) { DiscordError = "Couldn't get a code. Try again."; return; }
            StopWatching();
            var mine = watch = new CancellationTokenSource();
            Code = made;
            try
            {
                for (var i = 0; i < WatchTimes; i++)
                {
                    await delay(WatchEveryMs, mine.Token).ConfigureAwait(false);
                    DiscordStatus s = null;
                    try { s = await api.DiscordStatusAsync(mine.Token).ConfigureAwait(false); } catch (OperationCanceledException) { throw; } catch (Exception) { }
                    if (s?.Linked == true) { Discord = s; Code = null; return; }
                }
                Code = null;
            }
            catch (OperationCanceledException) { /* cancelled: Cancel already took the code away */ }
        }

        public void CancelDiscordCode()
        {
            StopWatching();
            Code = null;
        }

        void StopWatching()
        {
            var w = watch;
            watch = null;
            if (w != null) { w.Cancel(); }
        }

        public async Task UnlinkDiscordAsync()
        {
            try
            {
                await api.DiscordUnlinkAsync().ConfigureAwait(false);
                Discord = new DiscordStatus { Linked = false, Hint = Discord?.Hint };
            }
            catch (Exception e) { DiscordError = Friendly.Message(e); }
        }

        /// <summary>
        /// What to show with the code: the server's hint (the word CODE stands for the code), then what the helper on Discord
        /// understands ("link" and the code), then how long it works.
        /// </summary>
        public static string CodeHint(DiscordCode c)
        {
            var code = c?.Code ?? "";
            var hint = string.IsNullOrWhiteSpace(c?.Hint) ? "Send this code to the Tachyon helper on Discord." : c.Hint.Trim();
            var line = hint.Replace("CODE", code);
            if (!line.EndsWith(".") && !line.EndsWith("!")) line += ".";
            if (hint.IndexOf("link", StringComparison.OrdinalIgnoreCase) < 0) line += " Say: link " + code + ".";
            return line + " The code works for ten minutes; this shows when it's linked.";
        }
    }
}
