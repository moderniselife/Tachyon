using System;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Services;
using Windows.UI.Core;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.SignIn
{
    /// <summary>
    /// The "auth" route: shows a spinner while it works out which sign-in screen comes next (server address,
    /// sign-in, "Who's watching?") or opens the account's default profile, then moves on to Home.
    /// </summary>
    public sealed partial class AuthGatePage : Page
    {
        /// <summary>Navigation parameter: switch to the account's default profile first.</summary>
        public const string OpenDefault = "default";

        public AuthGatePage() => InitializeComponent();

        protected override async void OnNavigatedTo(NavigationEventArgs e)
        {
            // Navigating from inside a navigation is refused, so step out of it first.
            await Dispatcher.RunAsync(CoreDispatcherPriority.Normal, () => { });
            if (e.Parameter as string == OpenDefault) await SwitchToDefaultAsync();
            AuthNav.Continue(Frame);
        }

        /// <summary>Opens in the account's default profile: switches to it first when the session is on another one.</summary>
        async System.Threading.Tasks.Task SwitchToDefaultAsync()
        {
            var settings = AppSession.Store.Current;
            var def = AuthFlow.StartProfile(settings.Profiles);
            try
            {
                if (def != null && settings.ProfileId != def.Id)
                {
                    var res = await AppSession.Api.SelectProfileAsync(def.Id, null);
                    AppSession.Store.SetProfileSession(res, def.Id);
                }
            }
            catch (Exception)
            {
                // fall through: Home opens on whichever profile the session already has
            }
            AppSession.PickedThisLaunch = true;
            AppSession.StartChecked = true;
        }
    }
}
