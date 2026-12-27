// A panel that slides in from the right over the video (the player's menus, Find subtitles, Watch together).
// It is a Popup, so the shell's Back handling (which leaves alone any screen that has a popup open) lets
// this close it first: B on a gamepad, Esc, the mouse's back button and a click outside all close it.
// UNVERIFIED locally: UWP builds only in CI.
using System;
using Tachyon.XboxNative.Design;
using Windows.UI.Core;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Controls.Primitives;
using Windows.UI.Xaml.Input;
using Windows.System;

namespace Tachyon.XboxNative.Player.Controls
{
    public sealed class PlayerSheet
    {
        static PlayerSheet current;

        /// <summary>Whether a sheet is open (the player pauses its auto-hide and its key shortcuts).</summary>
        public static bool IsOpen { get { return current != null; } }

        readonly Popup popup = new Popup();
        readonly Grid root = new Grid();
        readonly Border panel;
        readonly Action closed;
        readonly UIElement focusFirst;
        bool done;

        PlayerSheet(string title, UIElement body, double width, UIElement focusFirst, Action closed)
        {
            this.closed = closed;
            this.focusFirst = focusFirst;
            var bounds = Window.Current.Bounds;
            root.Width = bounds.Width;
            root.Height = bounds.Height;
            root.Background = Ui.Brush(0x99000000);
            root.XYFocusKeyboardNavigation = XYFocusKeyboardNavigationMode.Enabled;
            root.Tapped += (s, e) => { if (ReferenceEquals(e.OriginalSource, root)) Close(); };
            root.KeyDown += OnKeyDown;
            root.PreviewKeyDown += OnPreviewKeyDown;
            root.Loaded += (s, e) => GiveFocus();

            var grid = new Grid { RowSpacing = 16 };
            grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            grid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
            var heading = Kit.Text(title, 34, "InkBrush", true);
            heading.Margin = new Thickness(8, 0, 0, 0);
            grid.Children.Add(heading);
            var scroller = new ScrollViewer
            {
                VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
                HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
                Content = body,
                IsTabStop = false,
            };
            Grid.SetRow(scroller, 1);
            grid.Children.Add(scroller);

            panel = new Border
            {
                Width = width,
                MaxWidth = Math.Max(300, bounds.Width - 128),
                MaxHeight = Math.Max(300, bounds.Height - 96),
                HorizontalAlignment = HorizontalAlignment.Right,
                VerticalAlignment = VerticalAlignment.Center,
                Margin = new Thickness(0, 0, 64, 0),
                Padding = new Thickness(28),
                CornerRadius = new CornerRadius(28),
                Background = Ui.Brush(0xF2121319),
                BorderBrush = Kit.Brush("LineBrush"),
                BorderThickness = new Thickness(1),
                Child = grid,
            };
            root.Children.Add(panel);
            popup.Child = root;
            Window.Current.SizeChanged += OnWindowSize;
            SystemNavigationManager.GetForCurrentView().BackRequested += OnBackRequested;
        }

        /// <summary>
        /// Opens a sheet. <paramref name="body"/> is what scrolls under the title; <paramref name="focusFirst"/> takes focus
        /// when it opens (the first focusable thing when null). Only one sheet is open at a time: opening another closes the first.
        /// </summary>
        public static PlayerSheet Show(string title, UIElement body, double width = 640, UIElement focusFirst = null, Action closed = null)
        {
            if (current != null) current.Close();
            var sheet = new PlayerSheet(title, body, width, focusFirst, closed);
            current = sheet;
            sheet.popup.IsOpen = true;
            return sheet;
        }

        public void Close()
        {
            if (done) return;
            done = true;
            if (ReferenceEquals(current, this)) current = null;
            popup.IsOpen = false;
            Window.Current.SizeChanged -= OnWindowSize;
            SystemNavigationManager.GetForCurrentView().BackRequested -= OnBackRequested;
            if (closed != null) closed();
        }

        void GiveFocus()
        {
            var target = focusFirst as Control ?? FocusManager.FindFirstFocusableElement(root) as Control;
            if (target != null) target.Focus(FocusState.Programmatic);
        }

        void OnWindowSize(object sender, WindowSizeChangedEventArgs e)
        {
            root.Width = e.Size.Width;
            root.Height = e.Size.Height;
            // the panel keeps to the window: a smaller window shrinks it and the body under the title scrolls
            panel.MaxWidth = Math.Max(300, e.Size.Width - 128);
            panel.MaxHeight = Math.Max(300, e.Size.Height - 96);
        }

        // The shell's own handler runs first, sees this popup open and does nothing; this one then closes it.
        void OnBackRequested(object sender, BackRequestedEventArgs e)
        {
            if (done) return;
            e.Handled = true;
            Close();
        }

        // The D-pad stays inside the panel: Up or Down at the first or last item (and Left or Right) stay put
        // instead of moving focus to the player controls underneath, until Back closes the sheet.
        void OnPreviewKeyDown(object sender, KeyRoutedEventArgs e)
        {
            FocusNavigationDirection dir;
            switch (e.Key)
            {
                case VirtualKey.Up: case VirtualKey.GamepadDPadUp: case VirtualKey.GamepadLeftThumbstickUp: dir = FocusNavigationDirection.Up; break;
                case VirtualKey.Down: case VirtualKey.GamepadDPadDown: case VirtualKey.GamepadLeftThumbstickDown: dir = FocusNavigationDirection.Down; break;
                case VirtualKey.Left: case VirtualKey.GamepadDPadLeft: case VirtualKey.GamepadLeftThumbstickLeft: dir = FocusNavigationDirection.Left; break;
                case VirtualKey.Right: case VirtualKey.GamepadDPadRight: case VirtualKey.GamepadLeftThumbstickRight: dir = FocusNavigationDirection.Right; break;
                default: return;
            }
            if (e.OriginalSource is TextBox && (dir == FocusNavigationDirection.Left || dir == FocusNavigationDirection.Right)) return;
            var next = FocusManager.FindNextFocusableElement(dir) as DependencyObject;
            if (next == null || !IsInside(next)) e.Handled = true;
        }

        bool IsInside(DependencyObject element)
        {
            for (var d = element; d != null; d = Windows.UI.Xaml.Media.VisualTreeHelper.GetParent(d))
                if (ReferenceEquals(d, root)) return true;
            return false;
        }

        void OnKeyDown(object sender, KeyRoutedEventArgs e)
        {
            if (e.Key == VirtualKey.Escape) { e.Handled = true; Close(); }
        }
    }
}
