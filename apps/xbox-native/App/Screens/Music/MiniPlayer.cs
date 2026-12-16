using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Player;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.MusicScreens
{
    /// <summary>
    /// The mini player under every page while music plays (MiniPlayer in Android's MusicScreens.kt): the cover, the track and
    /// artist (press to open Now Playing), Pause or Play and Next. It sits in the shell's mini player slot. It steps aside for
    /// the video player (music pauses there) and for Now Playing, which has the same controls.
    /// </summary>
    public sealed class MiniPlayer : UserControl
    {
        static MiniPlayer shown;
        static bool hooked;

        readonly Grid art = new Grid { Width = 64, Height = 64 };
        readonly TextBlock title;
        readonly TextBlock line;
        readonly Button toggle;
        string showing;

        MiniPlayer()
        {
            var music = MusicPlayer.Instance;
            title = new TextBlock
            {
                Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), TextWrapping = TextWrapping.NoWrap,
                TextTrimming = TextTrimming.CharacterEllipsis,
            };
            line = new TextBlock { Style = RequestUi.Res<Style>("MetaStyle"), TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis };
            var text = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(title);
            text.Children.Add(line);
            var open = new Button
            {
                Style = RequestUi.Res<Style>("CardButtonStyle"), Content = text, HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Left,
            };
            open.Click += (s, e) => ShellPage.Current?.Go(RouteTable.NowPlaying);
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(open, "Open Now Playing");
            toggle = RequestUi.Pill("Pause", music.Toggle, false);
            var next = RequestUi.Pill("Next", music.Next, false);

            var row = new Grid { ColumnSpacing = 20 };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.Children.Add(art);
            Grid.SetColumn(open, 1);
            row.Children.Add(open);
            Grid.SetColumn(toggle, 2);
            row.Children.Add(toggle);
            Grid.SetColumn(next, 3);
            row.Children.Add(next);

            Margin = new Thickness(RequestUi.Gutter, 8, RequestUi.Gutter, 16);
            HorizontalContentAlignment = HorizontalAlignment.Stretch;
            Content = new GlassPanel { CornerRadius = new CornerRadius(36), Padding = new Thickness(20, 10, 20, 10), Content = row, HorizontalAlignment = HorizontalAlignment.Stretch };
            // listen only while in the slot (the same instance is put back after Now Playing or a film)
            Loaded += (s, e) => { music.Changed += Refresh; Refresh(); };
            Unloaded += (s, e) => music.Changed -= Refresh;
        }

        void Refresh()
        {
            var music = MusicPlayer.Instance;
            var now = music.Current;
            toggle.Content = music.IsPlaying ? "Pause" : "Play";
            if (now == null || now.Id == showing) return;
            showing = now.Id;
            title.Text = now.Title ?? "";
            line.Text = MusicLogic.NowLine(now);
            art.Children.Clear();
            art.Children.Add(MusicUi.Cover(CardItem_Media(now.Art), null, now.Title, 64));
        }

        static string CardItem_Media(string path) => LibraryScreens.CardItem.Media(path, 200);

        /// <summary>Puts the mini player in the shell's slot. Called when music starts.</summary>
        public static void Show()
        {
            var shell = ShellPage.Current;
            if (shell == null) return;
            if (!hooked)
            {
                hooked = true;
                shell.ContentHost.Navigated += OnNavigated;
                MusicPlayer.Instance.Stopped += Hide;
            }
            Place(shell, shell.ContentHost.SourcePageType);
        }

        static void Hide()
        {
            shown = null;
            ShellPage.Current?.SetMiniPlayer(null);
        }

        static void OnNavigated(object sender, NavigationEventArgs e) => Place(ShellPage.Current, e.SourcePageType);

        static void Place(ShellPage shell, System.Type page)
        {
            if (shell == null) return;
            var music = MusicPlayer.Instance;
            if (page == typeof(PlayerPage)) music.Pause();   // a film or an episode starts: the music waits
            if (!music.HasMedia || page == typeof(PlayerPage) || page == typeof(NowPlayingPage)) { shell.SetMiniPlayer(null); return; }
            if (shown == null) shown = new MiniPlayer();
            shell.SetMiniPlayer(shown);
        }
    }
}
