// Throw-away branch only: presses play for a test, against a fake server on this PC.
using System;
using System.Collections.Generic;
using System.IO;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.XboxNative.Shell;
using Windows.Storage;

namespace Tachyon.XboxNative.Services
{
    static class Smoke
    {
        public static bool Run(ShellPage shell)
        {
            var f = Path.Combine(ApplicationData.Current.LocalFolder.Path, "case.txt");
            if (!File.Exists(f)) return false;
            var id = File.ReadAllText(f).Trim();
            AppSession.Start();
            AppSession.PickedThisLaunch = true;
            AppSession.StartChecked = true;
            var p = new Profile { Id = "1", Name = "Test" };
            AppSession.Store.JoinServer("http://127.0.0.1:8790", new LoginResponse { Token = "t", User = new User { Id = "1", Name = "test" }, Profiles = new List<Profile> { p } });
            AppSession.Store.SetProfile("1");
            var _ = Go(shell, id);
            return true;
        }

        static async Task Go(ShellPage shell, string id)
        {
            shell.GoTop(RouteTable.Home);
            await Task.Delay(4000);
            Log("home shown, pressing play on " + id);
            shell.Go(RouteTable.Player, id);
            for (var i = 0; i < 12; i++) { await Task.Delay(1000); Log("alive " + i); }
            shell.GoBack();
            await Task.Delay(3000);
            Log("DONE left the player, still alive");
        }

        static void Log(string s) => File.AppendAllText(Path.Combine(ApplicationData.Current.LocalFolder.Path, "smoke.log"), DateTime.UtcNow.ToString("HH:mm:ss.fff ") + s + "\n");
    }
}
