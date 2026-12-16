using System;
using Tachyon.Core.Design;
using Windows.Devices.Input;
using Windows.System.Profile;
using Windows.UI.ViewManagement;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;

namespace Tachyon.XboxNative.Shell
{
    /// <summary>
    /// Mouse and keyboard on a Windows PC: the same app runs there as on an Xbox. This holds what the shell and the screens share
    /// (are we on a console, is a text box being typed in, full screen); the rules are in Core (<see cref="PcInputLogic"/>, tested).
    /// Nothing here changes what a controller does.
    /// </summary>
    internal static class PcInput
    {
        /// <summary>True on an Xbox, false on a PC (and anywhere else). Asked once.</summary>
        public static bool IsXbox { get; } = Detect();

        static bool Detect()
        {
            try { return PcInputLogic.IsXbox(AnalyticsInfo.VersionInfo.DeviceFamily); }
            catch (Exception) { return false; }
        }

        /// <summary>A text box, password box or search box has the focus: keys like Backspace, Space and F belong to it.</summary>
        public static bool IsTextEntry(object focused) =>
            focused is TextBox || focused is PasswordBox || focused is AutoSuggestBox || focused is RichEditBox
            || (focused is ComboBox combo && combo.IsEditable);

        public static bool IsTextEntryFocused() => IsTextEntry(FocusManager.GetFocusedElement());

        public static bool IsMouse(Windows.UI.Core.PointerEventArgs e) =>
            e.CurrentPoint.PointerDevice.PointerDeviceType == PointerDeviceType.Mouse;

        public static void ToggleFullScreen()
        {
            try
            {
                var v = ApplicationView.GetForCurrentView();
                if (v.IsFullScreenMode) v.ExitFullScreenMode(); else v.TryEnterFullScreenMode();
            }
            catch (Exception) { /* a window that cannot go full screen stays as it is */ }
        }

        /// <summary>The player's Space key on a PC: play or pause whatever has the focus (a focused button would otherwise take the Space). False on a console or in a text box.</summary>
        public static bool SpaceTogglesPlayback(KeyRoutedEventArgs e) =>
            !IsXbox && e.Key == Windows.System.VirtualKey.Space && !IsTextEntryFocused();
    }
}
