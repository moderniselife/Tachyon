using System;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Media.Imaging;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.PhotoScreens
{
    /// <summary>
    /// One photo at a time, full screen (PhotoViewer in Android's MediaScreens.kt), plus a slideshow. Left and Right step through
    /// the timeline while the buttons are hidden (and keep loading pages as the end comes near); A or Up/Down brings up the
    /// buttons: Previous, Next, Slideshow and Close. The parameter is a <see cref="PhotoViewerArgs"/>.
    /// </summary>
    public sealed partial class PhotoViewerPage : Page
    {
        const long HideAfterMs = 4000;

        readonly Grid root = new Grid { Background = new SolidColorBrush(Windows.UI.Colors.Black) };
        readonly Image picture = new Image { Stretch = Stretch.Uniform };
        readonly Spinner spinner = new Spinner { Visibility = Visibility.Collapsed };
        readonly TextBlock name = new TextBlock { FontSize = 30, TextTrimming = TextTrimming.CharacterEllipsis };
        readonly TextBlock caption = new TextBlock { FontSize = 24, TextTrimming = TextTrimming.CharacterEllipsis };
        readonly Grid bar = new Grid { VerticalAlignment = VerticalAlignment.Bottom, Visibility = Visibility.Collapsed };
        readonly Button previous = Pill("Previous");
        readonly Button next = Pill("Next");
        readonly Button slides = Pill("Slideshow");
        readonly Button close = Pill("Close");
        readonly DispatcherTimer slideTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(PhotoLogic.SlideshowMs) };
        readonly DispatcherTimer hideTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(HideAfterMs) };
        PhotoViewerArgs args;
        PhotosVm vm;
        int index;
        bool running;
        BitmapImage preloaded;
        int preloadedFor = -1;

        public PhotoViewerPage()
        {
            NavigationCacheMode = NavigationCacheMode.Disabled;
            name.Foreground = (Brush)Application.Current.Resources["InkBrush"];
            caption.Foreground = (Brush)Application.Current.Resources["Ink2Brush"];
            var texts = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
            texts.Children.Add(name);
            texts.Children.Add(caption);
            var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12, HorizontalAlignment = HorizontalAlignment.Right };
            buttons.Children.Add(previous);
            buttons.Children.Add(next);
            buttons.Children.Add(slides);
            buttons.Children.Add(close);
            bar.Padding = new Thickness(96, 48, 96, 48);
            bar.Background = new LinearGradientBrush
            {
                StartPoint = new Windows.Foundation.Point(0, 0), EndPoint = new Windows.Foundation.Point(0, 1),
                GradientStops =
                {
                    new GradientStop { Color = Windows.UI.Color.FromArgb(0x00, 0, 0, 0), Offset = 0 },
                    new GradientStop { Color = Windows.UI.Color.FromArgb(0xC0, 0, 0, 0), Offset = 1 },
                },
            };
            bar.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            bar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            bar.Children.Add(texts);
            Grid.SetColumn(buttons, 1);
            bar.Children.Add(buttons);

            root.Children.Add(picture);
            root.Children.Add(spinner);
            root.Children.Add(bar);
            Content = root;
            IsTabStop = true;

            previous.Click += (s, e) => { Step(-1); Poke(); };
            next.Click += (s, e) => { Step(1); Poke(); };
            slides.Click += (s, e) => ToggleSlideshow();
            close.Click += (s, e) => Leave();
            slideTimer.Tick += (s, e) => Advance();
            hideTimer.Tick += (s, e) => { hideTimer.Stop(); HideBar(); };
            picture.ImageOpened += (s, e) => spinner.Visibility = Visibility.Collapsed;
            picture.ImageFailed += (s, e) => spinner.Visibility = Visibility.Collapsed;
            PreviewKeyDown += OnKeyDown;
            Tapped += (s, e) => { if (bar.Visibility == Visibility.Visible) HideBar(); else Poke(); };
            Unloaded += (s, e) => { slideTimer.Stop(); hideTimer.Stop(); };
        }

        static Button Pill(string label) => new Button { Style = (Style)Application.Current.Resources["TButtonStyle"], Content = label };

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            args = e.Parameter as PhotoViewerArgs;
            ShellPage.Current?.SetBarVisible(false);
            if (args == null || args.Vm == null || args.Vm.Items.Count == 0) { Leave(); return; }
            vm = args.Vm;
            index = Math.Max(0, Math.Min(args.Index, vm.Items.Count - 1));
            Show();
            if (args.Slideshow) ToggleSlideshow();
            else Poke();
            var idle = Dispatcher.RunIdleAsync(a => Focus(FocusState.Programmatic));
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            slideTimer.Stop();
            hideTimer.Stop();
            picture.Source = null;
            preloaded = null;
        }

        void Leave()
        {
            if (!ShellPage.Current.GoBack()) ShellPage.Current.GoTop(RouteTable.Home);
        }

        // ---- the picture ----

        BitmapImage Load(int i)
        {
            var s = AppSession.Store.Current;
            var url = Urls.Media(s.ServerUrl, PhotoLogic.LargeUrl(vm.Items[i].Id), s.Token);
            return new BitmapImage(new Uri(url)) { DecodePixelWidth = 1920 };
        }

        void Show()
        {
            if (vm.Items.Count == 0) { Leave(); return; }
            index = Math.Max(0, Math.Min(index, vm.Items.Count - 1));
            args.Index = index;
            var p = vm.Items[index];
            if (preloadedFor == index && preloaded != null) { picture.Source = preloaded; spinner.Visibility = Visibility.Collapsed; }
            else { spinner.Visibility = Visibility.Visible; picture.Source = Load(index); }
            name.Text = string.IsNullOrEmpty(p.Name) ? "Photo" : p.Name;
            caption.Text = PhotoLogic.Caption(p, index, vm.Items.Count) + (vm.Done ? "" : "+");
            previous.IsEnabled = index > 0;
            next.IsEnabled = index < vm.Items.Count - 1 || !vm.Done;
            if (vm.NeedsMore(index)) _ = vm.LoadMoreAsync();
            // get the next one ready, so stepping is quick
            if (index + 1 < vm.Items.Count) { preloadedFor = index + 1; preloaded = Load(index + 1); }
            else { preloadedFor = -1; preloaded = null; }
        }

        void Step(int delta)
        {
            var to = PhotoLogic.Step(index, delta, vm.Items.Count);
            if (to == index) { if (delta > 0 && !vm.Done) _ = vm.LoadMoreAsync(); return; }
            index = to;
            Show();
        }

        // ---- the slideshow ----

        void ToggleSlideshow()
        {
            running = !running;
            slides.Content = running ? "Pause slideshow" : "Slideshow";
            if (running) { slideTimer.Start(); HideBar(); }
            else { slideTimer.Stop(); Poke(); }
        }

        void Advance()
        {
            var to = PhotoLogic.SlideshowNext(index, vm.Items.Count, vm.Done);
            if (to == index) { if (!vm.Done) _ = vm.LoadMoreAsync(); return; }
            index = to;
            Show();
        }

        // ---- the buttons ----

        void Poke()
        {
            var was = bar.Visibility == Visibility.Visible;
            bar.Visibility = Visibility.Visible;
            hideTimer.Stop();
            hideTimer.Start();
            if (!was) (next.IsEnabled ? next : close).Focus(FocusState.Programmatic);
        }

        void HideBar()
        {
            hideTimer.Stop();
            if (bar.Visibility != Visibility.Visible) return;
            bar.Visibility = Visibility.Collapsed;
            Focus(FocusState.Programmatic);
        }

        void OnKeyDown(object sender, KeyRoutedEventArgs e)
        {
            var k = e.Key;
            var shown = bar.Visibility == Visibility.Visible;
            if (shown) { hideTimer.Stop(); hideTimer.Start(); }
            if (k == VirtualKey.Left || k == VirtualKey.GamepadDPadLeft || k == VirtualKey.GamepadLeftThumbstickLeft)
            {
                if (shown) return; // moves between the buttons
                Step(-1); e.Handled = true;
            }
            else if (k == VirtualKey.Right || k == VirtualKey.GamepadDPadRight || k == VirtualKey.GamepadLeftThumbstickRight)
            {
                if (shown) return;
                Step(1); e.Handled = true;
            }
            else if (k == VirtualKey.Up || k == VirtualKey.Down || k == VirtualKey.GamepadDPadUp || k == VirtualKey.GamepadDPadDown
                     || k == VirtualKey.GamepadLeftThumbstickUp || k == VirtualKey.GamepadLeftThumbstickDown)
            {
                if (!shown) { Poke(); e.Handled = true; }
            }
            else if ((k == VirtualKey.Enter || k == VirtualKey.GamepadA || k == VirtualKey.Space) && !shown && ReferenceEquals(FocusManager.GetFocusedElement(), this))
            {
                Poke(); e.Handled = true;
            }
        }
    }
}
