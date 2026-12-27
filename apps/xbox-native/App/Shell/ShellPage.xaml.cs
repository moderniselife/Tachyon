using System;
using System.Collections.Generic;
using System.Linq;
using Tachyon.Core.Design;
using Tachyon.XboxNative.Design;
using Windows.System;
using Windows.UI.Core;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Controls.Primitives;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Media.Animation;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.Shell
{
    /// <summary>
    /// The app's frame (Shell in Root.kt, TV branch): the top bar (wordmark, one frosted capsule of
    /// places, the profile picture), the page under it, and a slot for the mini player. Every screen
    /// opens inside it through <see cref="Go"/> and <see cref="GoTop"/>; Back (B on a gamepad, Esc, the
    /// mouse's back button, Alt+Left) goes back one page, and from the first page of a stack to Home.
    /// Sign-in, a title's page and the player draw the whole screen and hide the bar.
    /// </summary>
    public sealed partial class ShellPage : Page
    {
        sealed class Entry
        {
            public string Route;
            public object Parameter;
            /// <summary>What had the cursor when something was opened over this page; Back puts it there again.</summary>
            public FocusMark Focus;
            public NavTarget Target => new NavTarget(Route, Parameter as string);
        }

        public static ShellPage Current { get; private set; }

        readonly Router router = Router.Default;
        // what the frame's own back stack holds, entry for entry, so we know where each page was
        readonly List<Entry> back = new List<Entry>();
        Entry current;
        ShellFeatures features = new ShellFeatures();
        DateTime lastBack = DateTime.MinValue;

        /// <summary>A page that wants Back for itself first (the player's lone Skip or Next episode prompt) sets this; true = it took it.</summary>
        public Func<bool> BackHook { get; set; }
        readonly DispatcherTimer openedAt = new DispatcherTimer { Interval = TimeSpan.FromSeconds(8) };
        bool chromeForced = true;

        public ShellPage()
        {
            InitializeComponent();
            Current = this;
            // Pages change at once. (The system's entrance slides and fades every page in, on top of its own loading.)
            ContentFrame.ContentTransitions = new TransitionCollection();
            openedAt.Tick += (s, e) => { openedAt.Stop(); Services.RunMarker.Opened(); };
            BuildBar();
            InstallPcInput();

            SystemNavigationManager.GetForCurrentView().BackRequested += (s, e) => { if (TryBack()) e.Handled = true; };
            var window = Window.Current;
            window.Dispatcher.AcceleratorKeyActivated += OnAcceleratorKey;
            window.CoreWindow.PointerPressed += OnPointerPressed;
            // No screen yet: the app opens sign-in, which goes on to Home (opening Home here built it, and
            // started its server calls, before anyone had signed in).
        }

        /// <summary>What the server offers; the bar and Browse follow it. Safe to call again when it changes.</summary>
        public ShellFeatures Features
        {
            get => features;
            set
            {
                value = value ?? new ShellFeatures();
                if (value.Same(features)) return;
                features = value;
                // the bar is built again: put the cursor back on the place it was on
                var on = Items.Children.OfType<ToggleButton>().FirstOrDefault(b => b.FocusState != FocusState.Unfocused);
                var label = (on?.Tag as NavItem)?.Label;
                BuildBar();
                if (label != null) Items.Children.OfType<ToggleButton>().FirstOrDefault(b => ((NavItem)b.Tag).Label == label)?.Focus(FocusState.Programmatic);
            }
        }

        /// <summary>
        /// Asks the server what it has (libraries, Live TV, requests, YouTube) and shows those places. Called on the way into the app and
        /// when a profile is chosen; until it was, the bar had only Home, New &amp; Hot, My List and Browse.
        /// </summary>
        public async System.Threading.Tasks.Task LoadFeaturesAsync()
        {
            var profile = Services.AppSession.Store.Current.Profile?.Id;
            var found = await ShellFeatures.LoadAsync(Services.AppSession.Api, featuresFor == profile ? features : null);
            if (Services.AppSession.Store.Current.Profile?.Id != profile) return;
            featuresFor = profile;
            Features = found;
        }

        string featuresFor;

        /// <summary>The place being shown.</summary>
        public NavTarget Place => current?.Target;

        public Frame ContentHost => ContentFrame;

        // ---- navigation -------------------------------------------------------------------

        /// <summary>Opens a page on top of the current one; Back returns to it.</summary>
        public void Go(string route, object parameter = null)
        {
            if (route == null) return;
            if (current != null && current.Route == route && Equals(current.Parameter, parameter)) return;
            if (current != null)
            {
                current.Focus = PageFocus.Capture(ContentFrame.Content as DependencyObject);
                back.Add(current);
            }
            Show(route, parameter);
        }

        public void Go(NavTarget target) => Go(target.Route, target.Arg);

        /// <summary>
        /// Opens one of the bar's places: the stack starts over, with Home under it (so Back from
        /// anywhere ends at Home, as on Android: popUpTo Home).
        /// </summary>
        public void GoTop(string route, object parameter = null)
        {
            if (current != null && current.Route == route && Equals(current.Parameter, parameter)) { UpdateBar(); return; }
            back.Clear();
            if (route != RouteTable.Home && router.PageFor(RouteTable.Home) != null) back.Add(new Entry { Route = RouteTable.Home });
            Show(route, parameter);
            // Frame.Navigate has just pushed the page we left; the stack should be Home alone.
            ContentFrame.BackStack.Clear();
            if (route != RouteTable.Home && back.Count > 0)
                ContentFrame.BackStack.Add(new PageStackEntry(router.PageFor(RouteTable.Home), null, null));
        }

        public void GoTop(NavTarget target) => GoTop(target.Route, target.Arg);

        /// <summary>Back one page; from the first page of a stack, to Home. False when there is nowhere to go (Home itself).</summary>
        public bool GoBack()
        {
            if (ContentFrame.CanGoBack && back.Count > 0)
            {
                var previous = back[back.Count - 1];
                back.RemoveAt(back.Count - 1);
                SetCurrent(previous);
                ContentFrame.GoBack();
                PageFocus.RestoreSoon(ContentFrame, previous.Focus);
                return true;
            }
            if (current != null && current.Route != RouteTable.Home && router.PageFor(RouteTable.Home) != null)
            {
                GoTop(RouteTable.Home);
                return true;
            }
            return false;
        }

        void Show(string route, object parameter)
        {
            SetCurrent(new Entry { Route = route, Parameter = parameter });
            // if the app dies now, or in the next seconds while the page fills in, the next start says which screen it was
            Services.RunMarker.Opening(route);
            openedAt.Stop();
            openedAt.Start();
            // A route nobody registered yet opens the "not ready yet" page (Router.Navigate does the same).
            router.Navigate(ContentFrame, route, parameter);
        }

        void SetCurrent(Entry entry)
        {
            current = entry;
            chromeForced = true;   // a page that hid the bar must not keep it hidden for the next one (it asks again in its own OnNavigatedTo)
            Bar.Visibility = chromeForced && ShellNav.HasChrome(entry.Route) ? Visibility.Visible : Visibility.Collapsed;
            var under = entry.Route == RouteTable.Home;
            Grid.SetRow(ContentFrame, under ? 0 : 1);
            Grid.SetRowSpan(ContentFrame, under ? 2 : 1);
            BarShade.Visibility = under ? Visibility.Visible : Visibility.Collapsed;
            Ambient.SetArt(null); // the page that is coming sets its own
            UpdateBar();
            UpdatePcBack();
            DownloadScreens.OfflineHost.EnsureStarted();
            SystemNavigationManager.GetForCurrentView().AppViewBackButtonVisibility =
                ContentFrame.CanGoBack || (current != null && current.Route != RouteTable.Home)
                    ? AppViewBackButtonVisibility.Visible : AppViewBackButtonVisibility.Collapsed;
            // keep the gamepad cursor somewhere sensible once the page is in
            var dispatcher = Dispatcher;
            var _ = dispatcher.RunIdleAsync(a =>
            {
                if (Windows.UI.Xaml.Input.FocusManager.GetFocusedElement() == null) FocusSelected();
            });
        }

        // ---- slots the pages and areas use -------------------------------------------------------

        /// <summary>The profile's name shows as the first letter in the avatar.</summary>
        public void SetProfile(string name) => ProfileAvatar.Profile = name;

        /// <summary>The profile's picture: its colour and icon, else the first letter.</summary>
        public void SetProfile(Tachyon.Core.Profile profile)
        {
            ProfileAvatar.Profile = profile?.Name;
            ProfileAvatar.ColorHex = profile?.Color;
            ProfileAvatar.Icon = profile?.Icon;
        }

        /// <summary>The mini player under the page (null removes it).</summary>
        public void SetMiniPlayer(UIElement player)
        {
            MiniPlayerHost.Child = player;
            MiniPlayerHost.Visibility = player == null ? Visibility.Collapsed : Visibility.Visible;
        }

        /// <summary>The floating mini video player above the page (null removes it). See MiniVideo.</summary>
        public void SetMiniVideo(UIElement player)
        {
            MiniVideoLayer.Children.Clear();
            if (player != null) MiniVideoLayer.Children.Add(player);
        }

        /// <summary>The art the ambient backdrop shows while a page is up (an image address; null for none). It resets on every navigation.</summary>
        public void SetAmbient(string imageUrl) => Ambient.SetArt(imageUrl);

        /// <summary>Hides or shows the top bar for the current page (a page that needs the whole screen, a viewer).</summary>
        public void SetBarVisible(bool visible)
        {
            chromeForced = visible;
            Bar.Visibility = visible && current != null && ShellNav.HasChrome(current.Route) ? Visibility.Visible : Visibility.Collapsed;
        }

        // ---- the bar ---------------------------------------------------------------------------

        void BuildBar()
        {
            Items.Children.Clear();
            foreach (var item in ShellNav.TopBar(features))
            {
                var button = new ToggleButton { Tag = item, Style = Ui_Resource(item.IsSearch ? "NavIconStyle" : "NavPillStyle") };
                if (item.IsSearch)
                {
                    button.Content = new TIcon { Glyph = "Search", Size = 28 };
                    Windows.UI.Xaml.Automation.AutomationProperties.SetName(button, "Search");
                }
                else if (item.IsBrowse)
                {
                    var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
                    row.Children.Add(new TextBlock { Text = item.Label, VerticalAlignment = VerticalAlignment.Center });
                    row.Children.Add(new TIcon { Glyph = "Down", Size = 26 });
                    button.Content = row;
                    Windows.UI.Xaml.Automation.AutomationProperties.SetName(button, item.Label);
                }
                else button.Content = new TextBlock { Text = item.Label, VerticalAlignment = VerticalAlignment.Center };
                button.Click += OnItemClick;
                Items.Children.Add(button);
            }
            UpdateBar();
        }

        static Style Ui_Resource(string key) => (Style)Application.Current.Resources[key];

        void UpdateBar()
        {
            foreach (ToggleButton b in Items.Children)
            {
                var on = ((NavItem)b.Tag).IsSelected(current?.Target);
                b.IsChecked = on;
                // Browse's arrow is dark on the white pill, like its word (it was white on white)
                if (b.Content is StackPanel row && row.Children.OfType<TIcon>().FirstOrDefault() is TIcon arrow)
                    arrow.Foreground = Ui.Resource<Brush>(on ? "GroundBrush" : "Ink2Brush");
            }
        }

        void OnItemClick(object sender, RoutedEventArgs e)
        {
            var item = (NavItem)((ToggleButton)sender).Tag;
            GoTop(item.Target);
            UpdateBar(); // a click toggles the button; it stays as the page says
        }

        void OnTune(object sender, RoutedEventArgs e) => Go(RouteTable.Tune);

        void OnProfile(object sender, RoutedEventArgs e) => Go(RouteTable.Profiles, SignIn.ProfilesPage.Switching);

        void FocusSelected()
        {
            foreach (ToggleButton b in Items.Children)
                if (b.IsChecked == true && Bar.Visibility == Visibility.Visible) { b.Focus(FocusState.Programmatic); return; }
        }

        // ---- Back: B, Esc, Backspace, the mouse's right and back buttons, Alt+Left ---------------------------------------------

        /// <summary>One press can arrive as several events (the system's BackRequested and a key); only the first counts.</summary>
        bool TryBack()
        {
            if (VisualTreeHelper.GetOpenPopups(Window.Current).Count > 0) return false; // a dialog or menu is open: it takes Back itself
            var now = DateTime.UtcNow;
            if ((now - lastBack).TotalMilliseconds < 250) return true;
            var hook = BackHook;
            if (hook != null && hook()) { lastBack = now; return true; }
            if (!GoBack()) return false;
            lastBack = now;
            return true;
        }

        void OnAcceleratorKey(CoreDispatcher sender, AcceleratorKeyEventArgs e)
        {
            if (e.EventType != CoreAcceleratorKeyEventType.KeyDown && e.EventType != CoreAcceleratorKeyEventType.SystemKeyDown) return;
            var key = e.VirtualKey;
            bool wantsBack = key == VirtualKey.GamepadB || key == VirtualKey.GoBack;
            if (key == VirtualKey.Escape && !(Windows.UI.Xaml.Input.FocusManager.GetFocusedElement() is TextBox)
                && !(Windows.UI.Xaml.Input.FocusManager.GetFocusedElement() is PasswordBox)) wantsBack = true;
            if (key == VirtualKey.Left && e.EventType == CoreAcceleratorKeyEventType.SystemKeyDown) wantsBack = true; // Alt+Left
            if (e.EventType == CoreAcceleratorKeyEventType.KeyDown && PcBackspaceBack(key)) wantsBack = true;
            if (e.EventType == CoreAcceleratorKeyEventType.KeyDown && PcFullScreenKey(key)) { e.Handled = true; return; }
            if (wantsBack && TryBack()) e.Handled = true;
        }

        void OnPointerPressed(CoreWindow sender, PointerEventArgs e)
        {
            if ((e.CurrentPoint.Properties.IsXButton1Pressed || PcRightClickBack(e)) && TryBack()) e.Handled = true;
        }
    }
}
