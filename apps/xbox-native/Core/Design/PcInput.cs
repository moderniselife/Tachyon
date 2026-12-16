namespace Tachyon.Core.Design
{
    /// <summary>
    /// The rules for using the app with a mouse and keyboard on a Windows PC (the same app runs there as on an Xbox).
    /// Nothing here changes what a controller does: these only add ways in for the mouse and keys.
    /// </summary>
    public static class PcInputLogic
    {
        /// <summary>AnalyticsInfo.VersionInfo.DeviceFamily is "Windows.Xbox" on a console, "Windows.Desktop" on a PC.</summary>
        public static bool IsXbox(string deviceFamily) =>
            !string.IsNullOrEmpty(deviceFamily) && deviceFamily.IndexOf("Xbox", System.StringComparison.OrdinalIgnoreCase) >= 0;

        /// <summary>
        /// Whether a visible Back button shows on a page: only off the console (a controller has B), and not where there is nowhere to
        /// go back to (Home) or the page has its own (sign-in, profiles, the player).
        /// </summary>
        public static bool ShowBackButton(bool isXbox, string route)
        {
            if (isXbox || string.IsNullOrEmpty(route)) return false;
            return route != NavRoutes.Home && route != NavRoutes.Auth && route != NavRoutes.Profiles && route != NavRoutes.Player;
        }

        /// <summary>
        /// Whether Backspace and the mouse's right button mean Back on this page. Sign-in and profiles use Backspace and clicks
        /// themselves (the PIN pad), so they keep them.
        /// </summary>
        public static bool BackKeysApply(string route) => route != NavRoutes.Auth && route != NavRoutes.Profiles;

        /// <summary>The mouse wheel over a row that scrolls sideways: with Shift (or a sideways wheel) the row moves; otherwise the wheel scrolls the page under it. Returns pixels to move the row by, or 0.</summary>
        public static double RowWheelDelta(int wheelDelta, bool shift, bool horizontalWheel, double step = 1.0)
        {
            if (wheelDelta == 0) return 0;
            if (!shift && !horizontalWheel) return 0;
            // The turning wheel gives 120 a notch, positive away from the person (up): that moves the row left, so the sign flips.
            // A sideways wheel (tilt) is positive to the right.
            return (horizontalWheel ? wheelDelta : -wheelDelta) * step;
        }
    }
}
