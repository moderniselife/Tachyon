using System;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.Core.Playback;
using Tachyon.XboxNative.Player.Engine;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Tachyon.XboxNative.SignIn;
using Windows.UI.Core;
using Windows.UI.Text;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Controls.Primitives;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.SettingsScreens
{
    /// <summary>
    /// Settings (SettingsScreen in Android's SettingsScreen.kt): your taste, Discord, who is watching when Tachyon opens,
    /// grown-ups only, volume, subtitles, the account (switch profile, sign out) and the server (address, status, change it).
    /// Everything is a button the D-pad reaches in reading order; A presses, B goes back.
    /// Plex and other history imports, YouTube sign-in, accent colour and profile PINs and rating limits are not here yet.
    /// </summary>
    public sealed partial class SettingsPage : Page
    {
        readonly ScrollViewer scroll = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle") };
        readonly StackPanel body = new StackPanel { Spacing = 20, Padding = new Thickness(0, 24, 0, 120) };
        readonly RequestUi.FocusKeeper focus = new RequestUi.FocusKeeper();
        SettingsVm vm;
        ConnectionTestVm connection;
        bool focusedOnce;
        bool rendering;

        public SettingsPage()
        {
            scroll.Content = body;
            Content = scroll;
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            Detach();
            focusedOnce = false;
            vm = new SettingsVm(AppSession.Api, AppSession.Store);
            vm.PropertyChanged += OnVm;
            connection = new ConnectionTestVm(AppSession.Api);
            connection.PropertyChanged += OnVm;
            AppSession.Store.Changed += OnStore;
            Render();
            _ = StartAsync(vm);
            _ = RefreshSurroundAsync();
        }

        /// <summary>Reads the audio output once so "Automatic" can say what it will do, then redraws if that changed.</summary>
        async System.Threading.Tasks.Task RefreshSurroundAsync()
        {
            var before = SurroundProbe.Last;
            if (await SurroundProbe.ReadAsync() != before && vm != null) Render();
        }

        static async System.Threading.Tasks.Task StartAsync(SettingsVm v)
        {
            var hide = v.LoadHideAsync();
            var dub = v.LoadDubAsync();
            var email = v.LoadEmailAsync();
            await v.StartAsync();
            await email;
            await hide;
            await dub;
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            vm?.CancelDiscordCode();
            connection?.Cancel();
            Detach();
        }

        void Detach()
        {
            AppSession.Store.Changed -= OnStore;
            if (vm != null) vm.PropertyChanged -= OnVm;
            if (connection != null) connection.PropertyChanged -= OnVm;
        }

        // the view model and the store report from any thread
        void OnVm(object sender, PropertyChangedEventArgs e) => Refresh();
        void OnStore() => Refresh();

        void Refresh()
        {
            var _ = Dispatcher.RunAsync(CoreDispatcherPriority.Normal, Render);
        }

        // ---- the page ----

        void Render()
        {
            if (vm == null || rendering) return;
            rendering = true;
            try
            {
                var keep = focus.Current();
                focus.Clear();
                body.Children.Clear();
                var settings = AppSession.Store.Current;

                body.Children.Add(new TextBlock { Text = "Settings", Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) });

                Section("Your taste", s =>
                {
                    s.Children.Add(Note("The genres, shows and movies this profile loves. Discover on the Search page is built from them, on every device."));
                    s.Children.Add(Button("taste", "Change your picks", () => ShellPage.Current.Go(SearchRoutes.Taste, SearchRoutes.TasteEdit), true));
                });

                if (vm.Email != null) Section("Email", BuildEmail);

                Section("Connection test", BuildConnection);

                if (vm.Discord != null) Section("Discord", BuildDiscord);

                Section("Profiles", s =>
                {
                    var def = settings.Profiles.FirstOrDefault(p => p.IsDefault);
                    var choice = SettingsVm.OpensIn(settings);
                    s.Children.Add(Label("Edit profile"));
                    var edit = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
                    foreach (var p in settings.Profiles)
                    {
                        var target = p;
                        // a profile with a rating limit renames only itself (the server refuses the rest too)
                        if (settings.Profile?.MaxRating != null && target.Id != settings.Profile.Id) continue;
                        edit.Children.Add(Chip("edit:" + target.Id, target.Name, false, async () =>
                        {
                            var change = await RenameProfileDialog.AskAsync(target);
                            if (change != null) await vm.EditProfileAsync(target.Id, change);
                        }));
                    }
                    s.Children.Add(Scroller(edit));
                    s.Children.Add(Label("When Tachyon opens"));
                    var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
                    row.Children.Add(Chip("open:ask", "Ask who's watching", choice == "ask", () => _ = vm.OpensInAsync("ask", def?.Id)));
                    row.Children.Add(Chip("open:last", "Last profile", choice == "last", () => _ = vm.OpensInAsync("last", def?.Id)));
                    foreach (var p in settings.Profiles)
                    {
                        var id = p.Id;
                        row.Children.Add(Chip("open:" + id, "Open as " + p.Name, choice == id, () => _ = vm.OpensInAsync(id, def?.Id)));
                    }
                    s.Children.Add(Scroller(row));
                    s.Children.Add(Note(vm.Message ?? "Open as a profile is for every app on this account; the other two are for this device."));
                    s.Children.Add(Toggle("kids", "Grown-ups only", "The kids' cartoons in this profile's history stop counting, and no children's titles are suggested here.",
                        vm.Prefs?.NoKids == true, vm.Prefs != null, on => _ = vm.SetNoKidsAsync(on)));
                });

                Section("Hide categories", s =>
                {
                    s.Children.Add(Note("Anything in a category you pick here stays out of Home, Movies, Shows and Search for " + (settings.Profile?.Name ?? "this profile") + ". Other profiles aren't affected, and you can bring a category back any time."));
                    foreach (var g in vm.HideRows.GroupBy(r => r.Group))
                    {
                        s.Children.Add(Label(g.Key));
                        var wrap = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
                        foreach (var r in g)
                        {
                            var id = r.Id;
                            wrap.Children.Add(Chip("hide:" + id, r.Name, r.Hidden, () => _ = vm.ToggleHiddenAsync(id), !vm.HideSaving));
                            if (g.Key != "Narrower")
                            {
                                var name = r.Name;
                                wrap.Children.Add(Chip("hidein:" + id, "›", vm.HideTrail.Count > 0 && vm.HideTrail[0].Key == id, () => _ = vm.HideToAsync(0).ContinueWith(t => vm.OpenHideAsync(id, name)), true));
                            }
                        }
                        s.Children.Add(Scroller(wrap));
                    }
                    if (vm.HideTrail.Count > 0)
                    {
                        var crumbs = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
                        for (var i = 0; i < vm.HideTrail.Count; i++)
                        {
                            var depth = i + 1;
                            crumbs.Children.Add(Chip("hidecrumb:" + i, vm.HideTrail[i].Value, i == vm.HideTrail.Count - 1, () => _ = vm.HideToAsync(depth), true));
                        }
                        crumbs.Children.Add(Chip("hideclose", "Close", false, () => _ = vm.HideToAsync(0), true));
                        s.Children.Add(Label("Hide part of " + vm.HideTrail[0].Value));
                        s.Children.Add(Scroller(crumbs));
                        var parts = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
                        foreach (var n in vm.HideLevel)
                        {
                            var nid = n.Id; var nname = n.Name;
                            parts.Children.Add(Chip("hide:" + nid, nname, n.Hidden || n.HiddenAbove, () => _ = vm.ToggleHiddenAsync(nid), !vm.HideSaving && !n.HiddenAbove));
                            if (n.HasChildren) parts.Children.Add(Chip("hidein:" + nid, "›", false, () => _ = vm.OpenHideAsync(nid, nname), true));
                        }
                        s.Children.Add(Scroller(parts));
                    }
                    if (vm.HideRows.Any(r => r.Hidden)) s.Children.Add(Pad(Button("showall", "Show everything again", () => _ = vm.ShowEverythingAsync(), false)));
                    if (vm.HideError != null) s.Children.Add(Note(vm.HideError, true));
                });

                Section("Playback", s =>
                {
                    s.Children.Add(Toggle("even", "Even out volume", "Bring quiet titles up and loud ones down to a common level.", settings.EvenOutVolume, true, on => vm.SetEvenOutVolume(on)));
                    s.Children.Add(Label("Keep surround sound"));
                    var sur = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
                    sur.Children.Add(Chip("surround:auto", "Automatic", settings.KeepSurround == null, () => vm.SetKeepSurround(null)));
                    sur.Children.Add(Chip("surround:on", "On", settings.KeepSurround == true, () => vm.SetKeepSurround(true)));
                    sur.Children.Add(Chip("surround:off", "Off", settings.KeepSurround == false, () => vm.SetKeepSurround(false)));
                    s.Children.Add(Pad(sur));
                    s.Children.Add(Note(SurroundChoice.Note(settings.KeepSurround, SurroundProbe.Last)));
                    s.Children.Add(Toggle("stillask", "Ask if I'm still watching", "After several episodes in a row start by themselves with no button pressed, wait for an answer instead of playing the next one.", settings.AskStillWatching, true, on => vm.SetAskStillWatching(on)));
                    if (settings.AskStillWatching)
                    {
                        s.Children.Add(Label("Ask after this many episodes in a row"));
                        var counts = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
                        foreach (var n in Tachyon.Core.Playback.StillWatching.Choices)
                        {
                            var count = n;
                            counts.Children.Add(Chip("still:" + n, n.ToString(), settings.StillWatchingEpisodes == n, () => vm.SetStillWatchingEpisodes(count), true));
                        }
                        s.Children.Add(Scroller(counts));
                    }
                });

                Section("Subtitles", s =>
                {
                    var lang = vm.SubtitleLanguage;
                    s.Children.Add(Label("Subtitle language"));
                    var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
                    row.Children.Add(Chip("sub:none", "None", lang == "", () => _ = vm.SetSubtitleLanguageAsync(""), vm.Prefs != null));
                    foreach (var l in SettingsVm.SubtitleLanguages)
                    {
                        var code = l.Code;
                        row.Children.Add(Chip("sub:" + code, l.Name, lang == code, () => _ = vm.SetSubtitleLanguageAsync(code), vm.Prefs != null));
                    }
                    s.Children.Add(Scroller(row));
                    s.Children.Add(Toggle("autosub", "Always show subtitles",
                        lang.Length == 0 ? "Pick a language first." : "On for everything in this language. When a file has none, Tachyon downloads them as it starts.",
                        vm.Prefs?.AutoSubtitles == true, vm.Prefs != null && lang.Length > 0, on => _ = vm.SetAutoSubtitlesAsync(on)));
                });

                if (vm.Dub != null) Section("AI dubbing", s =>
                {
                    var lang = vm.DubLanguage;
                    s.Children.Add(Note("Hear films and shows in another language, spoken by an AI voice. It is made while you watch, so the first seconds can take a moment and the original sound plays meanwhile. Pick a language and every film starts dubbed; the Audio menu in the player can change it for one film."));
                    s.Children.Add(Label("Dub into"));
                    var all = new System.Collections.Generic.List<ToggleButton> { Chip("dub:none", "Off", lang == "", () => _ = vm.SetDubLanguageAsync(""), vm.Prefs != null) };
                    foreach (var l in vm.Dub.Languages)
                    {
                        var code = l.Code;
                        all.Add(Chip("dub:" + code, l.Name, DubLogic.SameLanguage(lang, code), () => _ = vm.SetDubLanguageAsync(code), vm.Prefs != null));
                    }
                    // many languages: several short rows, so every chip is reachable with the stick and the mouse
                    for (var i = 0; i < all.Count; i += 6)
                    {
                        var line = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
                        foreach (var chip in all.Skip(i).Take(6)) line.Children.Add(chip);
                        s.Children.Add(Scroller(line));
                    }
                    s.Children.Add(Label("Dub sound"));
                    var mixes = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
                    mixes.Children.Add(Chip("dubmix:duck", DubLogic.MixName(DubLogic.MixDuck), vm.DubMix == DubLogic.MixDuck, () => _ = vm.SetDubMixAsync(DubLogic.MixDuck), vm.Prefs != null));
                    mixes.Children.Add(Chip("dubmix:voice", DubLogic.MixName(DubLogic.MixVoice), vm.DubMix == DubLogic.MixVoice, () => _ = vm.SetDubMixAsync(DubLogic.MixVoice), vm.Prefs != null));
                    s.Children.Add(Scroller(mixes));
                });

                Section("Account", s =>
                {
                    s.Children.Add(Note((settings.User?.Name ?? "Signed in") + "  ·  profile " + (settings.Profile?.Name ?? "-")));
                    var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
                    if (settings.Profiles.Count > 1)
                        row.Children.Add(Button("switch", "Switch profile", () => ShellPage.Current.Go(RouteTable.Profiles, ProfilesPage.Switching), false));
                    row.Children.Add(Button("servers", "Switch server", SwitchServerAsync, false));
                    row.Children.Add(Button("signout", "Sign out", SignOutAsync, false));
                    s.Children.Add(Pad(row));
                });

                Section("Server", s =>
                {
                    s.Children.Add(Note(settings.ServerUrl ?? ""));
                    if (vm.StatusLoading) s.Children.Add(Note("Checking..."));
                    else if (vm.StatusError != null) s.Children.Add(Note(vm.StatusError, true));
                    else if (vm.Status != null)
                    {
                        var v = vm.Status;
                        s.Children.Add(Note("Version " + v.Version + (v.MedianStartMs != null ? "  ·  median start " + v.MedianStartMs + " ms" : "")));
                        foreach (var src in v.Sources)
                            s.Children.Add(Note((src.Online ? "Online" : "Offline") + "  " + src.Name + (src.LatencyMs != null ? "  " + src.LatencyMs + " ms" : ""), !src.Online));
                    }
                    s.Children.Add(Pad(Button("server", "Add another server", ChangeServerAsync, false)));
                });

                var meta = new TextBlock { Text = "Tachyon for Xbox " + AppVersion(), Style = RequestUi.Res<Style>("MetaStyle"), Margin = new Thickness(RequestUi.Gutter, 8, RequestUi.Gutter, 0), Opacity = 0.7 };
                body.Children.Add(meta);

                if (keep != null) { var idle = Dispatcher.RunIdleAsync(a => { if (!focus.Restore(keep)) focus.FocusFirst(); }); }
                else if (!focusedOnce)
                {
                    focusedOnce = true;
                    var idle = Dispatcher.RunIdleAsync(a => focus.FocusFirst());
                }
            }
            finally { rendering = false; }
        }

        readonly TextBox emailBox = new TextBox
        {
            PlaceholderText = "Email", FontSize = 30, MinHeight = 72, Width = 900, HorizontalAlignment = HorizontalAlignment.Left,
            IsSpellCheckEnabled = false, IsTextPredictionEnabled = false, InputScope = new Windows.UI.Xaml.Input.InputScope { Names = { new Windows.UI.Xaml.Input.InputScopeName(Windows.UI.Xaml.Input.InputScopeNameValue.EmailSmtpAddress) } },
            VerticalContentAlignment = VerticalAlignment.Center,
        };

        void BuildEmail(StackPanel s)
        {
            var m = vm.Email;
            s.Children.Add(Note(m.Email != null
                ? "Sign-in links go to " + m.Email + (m.SignInEnabled ? "." : ", once the person who runs this server turns that on.")
                : "Add an email to sign in on a new device without typing a password: we send a link that works once, for 15 minutes."));
            if (m.Pending != null && !m.Confirmed) s.Children.Add(Note("Waiting for you to open the link sent to " + m.Pending + "."));
            if (vm.EmailEditing || m.Email == null)
            {
                (emailBox.Parent as Panel)?.Children.Remove(emailBox);
                emailBox.Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0);
                s.Children.Add(emailBox);
                s.Children.Add(Pad(Button("emailsend", vm.EmailBusy ? "Please wait..." : "Send the link", () => _ = vm.SaveEmailAsync(emailBox.Text), true)));
                if (m.Email != null) s.Children.Add(Pad(Button("emailcancel", "Cancel", () => vm.EmailEditing = false, false)));
            }
            else
            {
                var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
                row.Children.Add(Button("emailchange", "Change", () => vm.EmailEditing = true, false));
                row.Children.Add(Button("emailremove", "Remove", () => _ = vm.RemoveEmailAsync(), false));
                s.Children.Add(row);
            }
            if (vm.EmailNote != null) s.Children.Add(Note(vm.EmailNote));
        }

        void BuildConnection(StackPanel s)
        {
            s.Children.Add(Note("See how good your connection to Tachyon is. If you have watched something, it also tests the link from Tachyon to where that title is stored (a disk, a cloud drive or a debrid service) and tells you which one is the slow part."));
            switch (connection.State)
            {
                case ConnectionTestVm.Phase.Running:
                    s.Children.Add(Note(connection.Line));
                    break;
                case ConnectionTestVm.Phase.Failed:
                    s.Children.Add(Note(connection.Error ?? "", true));
                    break;
                case ConnectionTestVm.Phase.Done:
                    s.Children.Add(Label(connection.Result.Verdict.Text));
                    foreach (var line in ConnectionLogic.Lines(connection.Result))
                        s.Children.Add(Note(line.Key + ": " + line.Value));
                    break;
            }
            var running = connection.State == ConnectionTestVm.Phase.Running;
            var label = running ? "Testing..." : connection.State == ConnectionTestVm.Phase.Idle ? "Run connection test" : "Test again";
            var run = Button("conntest", label, () => { if (!running) _ = connection.StartAsync(null, true); }, true);
            s.Children.Add(Pad(run));
        }

        void BuildDiscord(StackPanel s)
        {
            var d = vm.Discord;
            if (d.Linked)
            {
                s.Children.Add(Note("Linked. When you report a problem on Discord, the Tachyon helper can see your devices, what you played and how it went, and your reports, so it doesn't have to ask."));
                s.Children.Add(Pad(Button("unlink", "Unlink Discord", () => _ = vm.UnlinkDiscordAsync(), false)));
            }
            else if (vm.Code != null)
            {
                s.Children.Add(new TextBlock
                {
                    Text = vm.Code.Code, FontFamily = new FontFamily("Consolas"), FontSize = 72, FontWeight = FontWeights.SemiBold,
                    Foreground = RequestUi.Res<Brush>("InkBrush"), Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0),
                    // spaced out so the letters are easy to read from the sofa
                    CharacterSpacing = 300,
                });
                s.Children.Add(Note(SettingsVm.CodeHint(vm.Code)));
                s.Children.Add(Pad(Button("cancelcode", "Cancel", () => vm.CancelDiscordCode(), false)));
            }
            else
            {
                s.Children.Add(Note("Link your Discord account so the Tachyon helper on Discord can look up your devices, plays and reports when you ask it for help. You can unlink any time."));
                s.Children.Add(Pad(Button("link", "Link Discord", () => _ = vm.LinkDiscordAsync(), true)));
                if (vm.DiscordError != null) s.Children.Add(Note(vm.DiscordError, true));
            }
        }

        // ---- account and server ----

        async void SignOutAsync()
        {
            if (!await TDialog.ConfirmAsync("Sign out?", "You'll need to sign in again to watch on this Xbox.", "Sign out", "Cancel")) return;
            vm.SignOut();
            EndSession();
        }

        async void SwitchServerAsync()
        {
            if (await ServersDialog.RunAsync()) EndSession();
        }

        async void ChangeServerAsync()
        {
            if (!await TDialog.ConfirmAsync("Add another server?", "This server stays on your list with its sign-in. Switch back any time with Switch server.", "Add a server", "Cancel")) return;
            vm.ChangeServer();
            EndSession();
        }

        /// <summary>The sign-in is gone: "Who's watching?" is asked again next time, and the sign-in screens take over.</summary>
        static void EndSession()
        {
            AppSession.PickedThisLaunch = false;
            AppSession.StartChecked = false;
            ShellPage.Current.GoTop(RouteTable.Auth);
        }

        static string AppVersion()
        {
            try
            {
                var v = Windows.ApplicationModel.Package.Current.Id.Version;
                return v.Major + "." + v.Minor + "." + v.Build;
            }
            catch (Exception) { return ""; }
        }

        // ---- the pieces ----

        void Section(string title, Action<StackPanel> fill)
        {
            var card = new StackPanel { Spacing = 16 };
            card.Children.Add(new TextBlock { Text = title, Style = RequestUi.Res<Style>("RowTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), Margin = new Thickness(RequestUi.Gutter, 12, RequestUi.Gutter, 0) });
            fill(card);
            body.Children.Add(card);
        }

        static TextBlock Note(string text, bool error = false)
        {
            var t = RequestUi.Note(text);
            t.MaxWidth = 1400;
            t.HorizontalAlignment = HorizontalAlignment.Left;
            if (error) t.Foreground = new SolidColorBrush(Windows.UI.Color.FromArgb(255, 255, 138, 122));
            return t;
        }

        static TextBlock Label(string text) => new TextBlock
        {
            Text = text, Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), FontWeight = FontWeights.SemiBold,
            Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0),
        };

        static FrameworkElement Pad(FrameworkElement el)
        {
            el.Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0);
            el.HorizontalAlignment = HorizontalAlignment.Left;
            return el;
        }

        static FrameworkElement Scroller(StackPanel row)
            => Chips.Scroller(row);

        Button Button(string key, string label, Action click, bool primary)
        {
            var b = RequestUi.Pill(label, click, primary);
            focus.Reg(key, b);
            b.HorizontalAlignment = HorizontalAlignment.Left;
            if (primary) b.Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0);
            return b;
        }

        ToggleButton Chip(string key, string label, bool on, Action click, bool enabled = true)
        {
            var c = Chips.Make(key, label, on, (s, e) =>
            {
                ((ToggleButton)s).IsChecked = on;   // the page redraws from what was saved, so a click doesn't flip it by itself
                click();
            });
            c.IsEnabled = enabled;
            focus.Reg(key, c);
            return c;
        }

        /// <summary>A label and hint on the left and an On/Off button on the right (ToggleRow in Android's settings).</summary>
        FrameworkElement Toggle(string key, string label, string hint, bool on, bool enabled, Action<bool> set)
        {
            var row = new Grid { Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0), ColumnSpacing = 32, MaxWidth = 1500, HorizontalAlignment = HorizontalAlignment.Left };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var text = new StackPanel { Spacing = 4, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(new TextBlock { Text = label, Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), FontWeight = FontWeights.SemiBold });
            text.Children.Add(new TextBlock { Text = hint, Style = RequestUi.Res<Style>("MetaStyle"), TextWrapping = TextWrapping.WrapWholeWords });
            row.Children.Add(text);
            var b = new ToggleButton { Style = RequestUi.Res<Style>("TToggleStyle"), Content = on ? "On" : "Off", IsChecked = on, IsEnabled = enabled, MinWidth = 140, VerticalAlignment = VerticalAlignment.Center };
            b.Click += (s, e) =>
            {
                b.IsChecked = on;
                set(!on);
            };
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(b, label + ", " + (on ? "on" : "off"));
            focus.Reg(key, b);
            Grid.SetColumn(b, 1);
            row.Children.Add(b);
            return row;
        }
    }
}
