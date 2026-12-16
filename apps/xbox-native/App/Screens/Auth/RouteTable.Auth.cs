using Tachyon.XboxNative.SignIn;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        // "auth" is the way in: it works out whether to ask for the server, the sign-in, or the profile,
        // and carries on to Home when none is needed.
        static partial void RegisterAuth(Router r) => r.Map<AuthGatePage>(Auth);
    }
}
