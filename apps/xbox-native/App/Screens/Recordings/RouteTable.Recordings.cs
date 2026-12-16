using Tachyon.XboxNative.RecordingScreens;

namespace Tachyon.XboxNative.Shell
{
    public static partial class RouteTable
    {
        // Recordings: scheduled, running and finished DVR recordings, and the series rules.
        static partial void RegisterRecordings(Router r) => r.Map<RecordingsPage>(Recordings);
    }
}
