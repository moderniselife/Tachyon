using System;
using System.Globalization;
using Tachyon.Core.Diagnostics;

namespace Tachyon.XboxNative.Services
{
    /// <summary>The player's current step of PlaySafety, kept on the device for this version of the app.</summary>
    public static class PlaySafe
    {
        const string Key = "play_safety";
        static int step;

        public static int Step => step;

        /// <summary>At start: reads the step, and takes one down when the last run (its trail, else null) died soon after Play.</summary>
        public static void Start(string trail)
        {
            try
            {
                var store = new LocalSettingsStore();
                var saved = (store.Get(Key) ?? "").Split('|');
                var was = saved.Length == 2 && saved[0] == CrashLog.Version() && int.TryParse(saved[1], NumberStyles.Integer, CultureInfo.InvariantCulture, out var n) ? n : PlaySafety.Normal;
                step = PlaySafety.After(was, trail);
                store.Set(Key, CrashLog.Version() + "|" + step.ToString(CultureInfo.InvariantCulture));
            }
            catch (Exception) { step = PlaySafety.Normal; }
        }
    }
}
