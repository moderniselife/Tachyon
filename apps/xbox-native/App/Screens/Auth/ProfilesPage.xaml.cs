using System;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Shell;
using Tachyon.XboxNative.Services;
using Windows.System;
using Windows.UI;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.SignIn
{
    /// <summary>
    /// "Who's watching?", with the PIN pad for protected profiles, adding a profile, and "When Tachyon opens"
    /// (ported from Android's ProfileGate, ProfilePicker and PinEntry). Opened from Settings with the parameter
    /// "switch", it has a Cancel button and goes back instead of on to Home.
    /// </summary>
    public sealed partial class ProfilesPage : Page
    {
        /// <summary>Navigation parameter: opened from inside the app to switch profile.</summary>
        public const string Switching = "switch";

        readonly PinVm pin;
        readonly ProfilesVm profiles = new ProfilesVm(AppSession.Api, AppSession.Store);
        bool switching;

        public ProfilesPage()
        {
            InitializeComponent();
            pin = new PinVm(
                (id, p) => AppSession.Api.SelectProfileAsync(id, p),
                (res, prof) => AppSession.Store.SetProfileSession(res, prof.Id));
            BuildKeypad();
            KeyDown += OnPageKeyDown;
            Loaded += (s, e) => FocusFirst();
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            switching = e.Parameter as string == Switching;
            CancelButton.Visibility = switching ? Visibility.Visible : Visibility.Collapsed;
            BuildPicker();
        }

        async void OnSwitchServer(object sender, RoutedEventArgs e)
        {
            if (!await ServersDialog.RunAsync()) return;
            AppSession.PickedThisLaunch = false;
            AppSession.StartChecked = false;
            ShellPage.Current.GoTop(RouteTable.Auth);
        }

        // ---- the picker ----

        void BuildPicker()
        {
            var settings = AppSession.Store.Current;
            ProfileRow.Children.Clear();
            foreach (var p in settings.Profiles)
            {
                var profile = p;
                var avatar = new Design.Avatar
                {
                    Diameter = 112, Profile = p.Name, ColorHex = p.Color, Icon = p.Icon, HorizontalAlignment = HorizontalAlignment.Center,
                };
                var stack = new StackPanel { Spacing = 8 };
                stack.Children.Add(avatar);
                stack.Children.Add(new TextBlock { Text = p.Name, FontSize = 22, FontWeight = Windows.UI.Text.FontWeights.Medium, HorizontalAlignment = HorizontalAlignment.Center });
                if (p.HasPin) stack.Children.Add(Small("PIN"));
                if (p.IsDefault) stack.Children.Add(Small("Opens first"));
                // the focus lift (1.08 and the white outline) comes with the card style
                var button = new Button { Content = stack, Padding = new Thickness(16), Style = (Style)Application.Current.Resources["CardButtonStyle"] };
                button.Click += (s, e) => OnPick(profile);
                ProfileRow.Children.Add(button);
            }

            var add = new StackPanel { Spacing = 8 };
            add.Children.Add(new Border
            {
                Width = 112, Height = 112, CornerRadius = new CornerRadius(56), HorizontalAlignment = HorizontalAlignment.Center,
                Background = new SolidColorBrush(Color.FromArgb(13, 255, 255, 255)),
                Child = new TextBlock { Text = "+", FontSize = 54, FontWeight = Windows.UI.Text.FontWeights.Light, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center },
            });
            add.Children.Add(new TextBlock { Text = "Add profile", FontSize = 22, Opacity = 0.7, HorizontalAlignment = HorizontalAlignment.Center });
            var addButton = new Button { Content = add, Padding = new Thickness(16), Style = (Style)Application.Current.Resources["CardButtonStyle"] };
            addButton.Click += OnAddProfile;
            ProfileRow.Children.Add(addButton);

            // "When Tachyon opens": ask, or always open as one profile (every app on the account)
            DefaultRow.Children.Clear();
            DefaultSection.Visibility = settings.Profiles.Count > 1 ? Visibility.Visible : Visibility.Collapsed;
            var def = settings.Profiles.FirstOrDefault(p => p.IsDefault)?.Id;
            DefaultRow.Children.Add(DefaultButton("Ask who's watching", def == null, null));
            foreach (var p in settings.Profiles) DefaultRow.Children.Add(DefaultButton("Always " + p.Name, def == p.Id, p.Id));

            // Edit profile: pick one to rename
            RenameRow.Children.Clear();
            RenameSection.Visibility = settings.Profiles.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
            foreach (var p in settings.Profiles)
            {
                var target = p;
                var b = new Button { Content = p.Name, FontSize = 20, MinHeight = 48, Padding = new Thickness(24, 0, 24, 0), Style = (Style)Application.Current.Resources["TButtonStyle"] };
                b.Click += async (s, e) =>
                {
                    var edit = await RenameProfileDialog.AskAsync(target);
                    if (edit != null) await profiles.EditAsync(target.Id, edit);
                    BuildPicker();
                };
                RenameRow.Children.Add(b);
            }

            var message = pin.Error ?? profiles.Error;
            PickerError.Text = message ?? "";
            PickerError.Visibility = message == null ? Visibility.Collapsed : Visibility.Visible;
        }

        static TextBlock Small(string text) => new TextBlock { Text = text, FontSize = 14, Opacity = 0.55, HorizontalAlignment = HorizontalAlignment.Center };

        Button DefaultButton(string label, bool selected, string id)
        {
            var b = new Button
            {
                Content = (selected ? "✓ " : "") + label, FontSize = 20, MinHeight = 48, Padding = new Thickness(24, 0, 24, 0),
                Style = (Style)Application.Current.Resources[selected ? "PrimaryButtonStyle" : "TButtonStyle"],
            };
            b.Click += async (s, e) =>
            {
                await profiles.SetDefaultAsync(id);
                BuildPicker();
            };
            return b;
        }

        void FocusFirst()
        {
            if (PinPanel.Visibility == Visibility.Visible) return;
            (ProfileRow.Children.FirstOrDefault() as Control)?.Focus(FocusState.Programmatic);
        }

        async void OnPick(Profile p)
        {
            if (pin.Busy) return;
            // the profile this session already belongs to carries on without its PIN again
            if (p.Id == AppSession.Store.Current.ProfileId) { Finish(); return; }
            await pin.PickAsync(p);
            AfterPin();
        }

        // ---- adding a profile ----

        async void OnAddProfile(object sender, RoutedEventArgs e)
        {
            string rating = null;
            var name = new TextBox { PlaceholderText = "Name", MaxLength = 40, FontSize = 22 };
            var panel = new StackPanel { Spacing = 10, MinWidth = 520 };
            panel.Children.Add(new TextBlock { Text = "Each profile has its own Continue watching, watchlist and recommendations.", TextWrapping = TextWrapping.Wrap, Opacity = 0.7, FontSize = 16 });
            panel.Children.Add(name);
            panel.Children.Add(new TextBlock { Text = "Who's it for?", FontSize = 18, FontWeight = Windows.UI.Text.FontWeights.SemiBold });
            var hint = new TextBlock { TextWrapping = TextWrapping.Wrap, Opacity = 0.7, FontSize = 15 };
            foreach (var a in Audience.All)
            {
                var audience = a;
                var radio = new RadioButton { Content = a.Label + "  (" + a.Hint + ")", GroupName = "audience", FontSize = 18, IsChecked = a.Rating == null };
                radio.Checked += (s, args) =>
                {
                    rating = audience.Rating;
                    hint.Text = rating == null ? "" : "Anything rated above " + rating + " is hidden on this profile, on every device. Change it later in Settings.";
                };
                panel.Children.Add(radio);
            }
            panel.Children.Add(hint);
            var dialog = new ContentDialog { Title = "New profile", Content = panel, PrimaryButtonText = "Add", CloseButtonText = "Cancel", IsPrimaryButtonEnabled = false, DefaultButton = ContentDialogButton.Primary };
            name.TextChanged += (s, args) => dialog.IsPrimaryButtonEnabled = !string.IsNullOrWhiteSpace(name.Text);
            if (await dialog.ShowAsync() != ContentDialogResult.Primary) return;

            var added = await profiles.AddAsync(name.Text, rating);
            BuildPicker();
            if (added != null) OnPick(added);
        }

        // ---- the PIN pad ----

        void BuildKeypad()
        {
            var keys = new[] { "1", "2", "3", "4", "5", "6", "7", "8", "9", "<", "0", "OK" };
            for (var i = 0; i < keys.Length; i++)
            {
                var k = keys[i];
                var b = new Button
                {
                    Content = k, Width = 96, Height = 64, Padding = new Thickness(0),
                    Style = (Style)Application.Current.Resources[k == "OK" ? "PrimaryButtonStyle" : "TButtonStyle"],
                };
                b.Click += async (s, e) =>
                {
                    if (k == "<") pin.Backspace();
                    else if (k == "OK") { await pin.SubmitAsync(); AfterPin(); return; }
                    else pin.Digit(k[0]);
                    ShowPin();
                };
                Grid.SetRow(b, i / 3);
                Grid.SetColumn(b, i % 3);
                PinKeys.Children.Add(b);
            }
        }

        /// <summary>Shows what the PIN view model now says: done, the keypad, or back on the picker with a message.</summary>
        void AfterPin()
        {
            if (pin.Done) { Finish(); return; }
            if (pin.Target != null && pin.Target.HasPin) { ShowPin(); return; }
            ShowPicker();
        }

        void ShowPicker()
        {
            PinPanel.Visibility = Visibility.Collapsed;
            PickerPanel.Visibility = Visibility.Visible;
            BuildPicker();
            FocusFirst();
        }

        void ShowPin()
        {
            var p = pin.Target;
            if (p == null) { ShowPicker(); return; }
            var firstTime = PinPanel.Visibility != Visibility.Visible;
            PickerPanel.Visibility = Visibility.Collapsed;
            PinPanel.Visibility = Visibility.Visible;
            PinAvatar.Profile = p.Name;
            PinAvatar.ColorHex = p.Color;
            PinAvatar.Icon = p.Icon;
            PinTitle.Text = "Enter PIN for " + p.Name;
            PinError.Text = pin.Error ?? " ";
            PinDots.Children.Clear();
            var n = Math.Max(PinVm.MinLen, pin.Digits.Length);
            for (var i = 0; i < n; i++)
            {
                PinDots.Children.Add(new Windows.UI.Xaml.Shapes.Ellipse
                {
                    Width = 16, Height = 16,
                    Fill = new SolidColorBrush(i < pin.Digits.Length ? Color.FromArgb(255, 168, 184, 255) : Color.FromArgb(46, 255, 255, 255)),
                });
            }
            if (firstTime) (PinKeys.Children.FirstOrDefault() as Control)?.Focus(FocusState.Programmatic);
        }

        void OnPinBack(object sender, RoutedEventArgs e)
        {
            pin.Cancel();
            ShowPicker();
        }

        // Number keys, backspace and B (or Escape) work on the keypad as well as the on-screen keys.
        void OnPageKeyDown(object sender, KeyRoutedEventArgs e)
        {
            if (PinPanel.Visibility == Visibility.Visible)
            {
                var k = e.Key;
                if (k >= VirtualKey.Number0 && k <= VirtualKey.Number9) { pin.Digit((char)('0' + (k - VirtualKey.Number0))); ShowPin(); e.Handled = true; }
                else if (k >= VirtualKey.NumberPad0 && k <= VirtualKey.NumberPad9) { pin.Digit((char)('0' + (k - VirtualKey.NumberPad0))); ShowPin(); e.Handled = true; }
                else if (k == VirtualKey.Back) { pin.Backspace(); ShowPin(); e.Handled = true; }
                else if (k == VirtualKey.GamepadB || k == VirtualKey.Escape) { e.Handled = true; OnPinBack(this, null); }
            }
            else if (switching && (e.Key == VirtualKey.GamepadB || e.Key == VirtualKey.Escape))
            {
                e.Handled = true;
                OnCancelSwitch(this, null);
            }
        }

        // ---- leaving ----

        void OnCancelSwitch(object sender, RoutedEventArgs e)
        {
            // inside the shell its own back list must follow (Settings opens this page to switch)
            if (Shell.ShellPage.Current != null && Shell.ShellPage.Current.GoBack()) return;
            if (Frame.CanGoBack) Frame.GoBack();
        }

        void Finish()
        {
            AppSession.PickedThisLaunch = true;
            // in the app (the shell is up) Continue opens Home again on the chosen profile, with the avatar updated
            if (switching && Shell.ShellPage.Current == null && Frame.CanGoBack) Frame.GoBack();
            else AuthNav.Continue(Frame);
        }
    }
}
