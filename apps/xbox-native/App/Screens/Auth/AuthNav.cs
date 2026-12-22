using Tachyon.Core;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using System.Numerics;
using Tachyon.XboxNative.Design;
using Windows.UI;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Hosting;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Media.Imaging;

namespace Tachyon.XboxNative.SignIn
{
    /// <summary>Where the sign-in screens go next (the logic is AuthFlow in Core, ported from Android's TachyonRoot).</summary>
    static class AuthNav
    {
        /// <summary>Opens whichever screen the sign-in still needs, or Home when it needs none.</summary>
        public static void Continue(Frame frame)
        {
            switch (AuthFlow.Next(AppSession.Store.Current, AppSession.PickedThisLaunch, AppSession.StartChecked))
            {
                case AuthStep.Connect:
                    frame.Navigate(typeof(ConnectPage));
                    break;
                case AuthStep.SignIn:
                    frame.Navigate(typeof(LoginPage));
                    break;
                case AuthStep.DefaultProfile:
                    frame.Navigate(typeof(AuthGatePage), AuthGatePage.OpenDefault);
                    break;
                case AuthStep.ChooseProfile:
                    AppSession.StartChecked = true;
                    frame.Navigate(typeof(ProfilesPage));
                    break;
                default:
                    AppSession.StartChecked = true;
                    EnterApp(frame);
                    break;
            }
            // the sign-in screens are a flow of their own: B never walks back through them
            frame.BackStack.Clear();
        }

        /// <summary>Signed in and a profile chosen: Home opens through the shell (so its top bar and Back follow), with the profile's picture.</summary>
        static void EnterApp(Frame frame)
        {
            var shell = ShellPage.Current;
            if (shell == null)
            {
                Router.Default.Navigate(frame, RouteTable.Home);
                var __ = OfferTasteAsync(frame, null);
                return;
            }
            shell.SetProfile(AppSession.Store.Current.Profile);
            shell.GoTop(RouteTable.Home);
            var places = shell.LoadFeaturesAsync();
            var _ = OfferTasteAsync(frame, shell);
        }

        /// <summary>
        /// A profile that has neither finished nor skipped the taste set-up gets it once, right after sign-in (Android: TasteGate in
        /// TachyonRoot). It is the first-run set-up (no parameter, so it has Skip), opened on top of Home so Back returns there.
        /// A server that can't say, or a person who has already moved on, leaves everything as it is.
        /// </summary>
        static async System.Threading.Tasks.Task OfferTasteAsync(Frame frame, ShellPage shell)
        {
            try
            {
                var profile = AppSession.Store.Current.Profile?.Id;
                if (!await TasteGate.NeedsOnboardingAsync(AppSession.Api)) return;
                if (AppSession.Store.Current.Profile?.Id != profile) return;   // switched profile while asking
                if (shell != null)
                {
                    var place = shell.Place;
                    if (place != null && place.Route != RouteTable.Home) return;   // already somewhere else
                    shell.Go(SearchRoutes.Taste);
                }
                else Router.Default.Navigate(frame, SearchRoutes.Taste);
            }
            catch (System.Exception) { /* the taste set-up can wait for the next sign-in */ }
        }

        public static Color ParseColor(string hex, Color fallback)
        {
            if (string.IsNullOrWhiteSpace(hex)) return fallback;
            var h = hex.Trim().TrimStart('#');
            try
            {
                if (h.Length == 6)
                    return Color.FromArgb(255, System.Convert.ToByte(h.Substring(0, 2), 16), System.Convert.ToByte(h.Substring(2, 2), 16), System.Convert.ToByte(h.Substring(4, 2), 16));
                if (h.Length == 8)
                    return Color.FromArgb(System.Convert.ToByte(h.Substring(0, 2), 16), System.Convert.ToByte(h.Substring(2, 2), 16), System.Convert.ToByte(h.Substring(4, 2), 16), System.Convert.ToByte(h.Substring(6, 2), 16));
            }
            catch (System.FormatException) { }
            return fallback;
        }

        /// <summary>
        /// Fills a grid with staggered columns of posters (the sign-in backdrop, PosterWall in AuthScreens.kt:
        /// nine columns, blurred 26, at 60 %). The blur is a frosted layer put over the wall (the wall's parent
        /// is a Grid), so the posters stay sharp underneath and the glass card still sits above both.
        /// </summary>
        public static void FillPosterWall(Grid wall, System.Collections.Generic.IList<string> posters)
        {
            wall.Children.Clear();
            wall.ColumnDefinitions.Clear();
            if (posters == null || posters.Count == 0) return;
            const int columns = 9, rows = 4;
            for (var c = 0; c < columns; c++)
            {
                wall.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                var col = new StackPanel { Margin = new Thickness(9, c % 2 == 0 ? -90 : 30, 9, 0), Spacing = 18 };
                for (var r = 0; r < rows; r++)
                {
                    var url = posters[(c * rows + r) * 7 % posters.Count];
                    var box = new Border { Height = 330, CornerRadius = new CornerRadius(14), Background = Ui.Brush(0x0DFFFFFF) };
                    box.Child = new Image
                    {
                        Stretch = Stretch.UniformToFill,
                        Source = new BitmapImage(new System.Uri(url)) { DecodePixelWidth = 260 },
                    };
                    col.Children.Add(box);
                }
                Grid.SetColumn(col, c);
                wall.Children.Add(col);
            }
            AddWallBlur(wall);
        }

        static void AddWallBlur(Grid wall)
        {
            var parent = wall.Parent as Grid;
            if (parent == null) return;
            var tag = "PosterWallBlur";
            foreach (var child in parent.Children)
                if (child is Border existing && (string)existing.Tag == tag) return;
            var host = new Border { Tag = tag, IsHitTestVisible = false };
            var compositor = ElementCompositionPreview.GetElementVisual(host).Compositor;
            var brush = Blur.Backdrop(compositor, 26f);
            if (brush == null) return; // no blur on this device: the posters stay sharp, under the scrim
            var sprite = compositor.CreateSpriteVisual();
            sprite.Brush = brush;
            host.SizeChanged += (s, e) => sprite.Size = new Vector2((float)e.NewSize.Width, (float)e.NewSize.Height);
            ElementCompositionPreview.SetElementChildVisual(host, sprite);
            parent.Children.Insert(parent.Children.IndexOf(wall) + 1, host);
        }
    }
}
