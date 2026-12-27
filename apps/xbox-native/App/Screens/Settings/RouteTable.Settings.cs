using Tachyon.XboxNative.SettingsScreens;
using Tachyon.XboxNative.SignIn;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        /// <summary>Tune your recommendations: the heart next to the profile picture.</summary>
        public const string Tune = "tune";

        // Settings (the top bar's place of that name). The profile picture in the bar and "Switch profile" in Settings open
        // "profiles", the "Who's watching?" screen, so it is mapped here too (the Auth area's hook maps only the way in).
        static partial void RegisterSettings(Router r)
        {
            r.Map<SettingsPage>(Settings);
            r.Map<ProfilesPage>(Profiles);
            r.Map<TuneScreens.TunePage>(Tune);
        }
    }
}
