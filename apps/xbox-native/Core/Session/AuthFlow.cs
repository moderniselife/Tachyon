using System.Collections.Generic;
using System.Linq;

namespace Tachyon.Core
{
    public enum AuthStep
    {
        /// <summary>No server yet: ask for its address.</summary>
        Connect,
        /// <summary>A server but nobody signed in.</summary>
        SignIn,
        /// <summary>The account's default profile: switch to it without asking.</summary>
        DefaultProfile,
        /// <summary>Show "Who's watching?".</summary>
        ChooseProfile,
        /// <summary>Signed in and a profile is set: carry on to Home.</summary>
        Done,
    }

    /// <summary>Decides which sign-in screen comes next at start-up (ported from Android's TachyonRoot).</summary>
    public static class AuthFlow
    {
        /// <summary>The account's default profile when it opens without a question (not one with a PIN).</summary>
        public static Profile StartProfile(IEnumerable<Profile> profiles) => profiles.FirstOrDefault(p => p.IsDefault && !p.HasPin);

        /// <param name="pickedThisLaunch">A profile was already chosen since the app started.</param>
        /// <param name="startChecked">The start-up check already ran once this launch.</param>
        public static AuthStep Next(AppSettings s, bool pickedThisLaunch, bool startChecked)
        {
            if (string.IsNullOrWhiteSpace(s.ServerUrl)) return AuthStep.Connect;
            if (string.IsNullOrWhiteSpace(s.Token)) return AuthStep.SignIn;
            if (!pickedThisLaunch && !startChecked && StartProfile(s.Profiles) != null) return AuthStep.DefaultProfile;
            if ((s.AskProfileOnLaunch && !pickedThisLaunch && s.Profiles.Count > 0) || (s.ProfileId == null && s.Profiles.Count > 1))
                return AuthStep.ChooseProfile;
            return AuthStep.Done;
        }
    }
}
