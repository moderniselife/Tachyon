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
            Windows.UI.Xaml.Application.Current.Suspending += (x, y) => Log("SUSPENDED by Windows");
            var keep = new Windows.ApplicationModel.ExtendedExecution.ExtendedExecutionSession { Reason = Windows.ApplicationModel.ExtendedExecution.ExtendedExecutionReason.Unspecified };
            Log("keep running: " + await keep.RequestExtensionAsync());
            shell.GoTop(RouteTable.Home);
            await Task.Delay(4000);
            if (id.StartsWith("tab:"))
            {
                foreach (var r in id.Substring(4).Split(','))
                {
                    Log("opening " + r); shell.GoTop(r); Log("opened " + r);
                    await Task.Delay(3500); Log("alive on " + r + " (" + shell.ContentHost.Content.GetType().Name + "): " + Words((Windows.UI.Xaml.DependencyObject)shell.ContentHost.Content));
                    shell.GoTop(RouteTable.Home); await Task.Delay(2500); Log("back home");
                }
                Log("DONE tabs"); return;
            }
            if (id == "GO")
            {
                foreach (var r in new[] { "album", "artist", "nowplaying", "musicplaylist", "collection", "playlist", "book", "book-reader", "photo-viewer", "youtube-channel", RequestRoutes.MusicArtist, RequestRoutes.MusicAlbum })
                {
                    Log("opening " + r); shell.Go(r, "5"); await Task.Delay(2200);
                    Log("alive on " + r + " (" + shell.ContentHost.Content.GetType().Name + ")");
                    if (shell.Place.Route != RouteTable.Home) shell.GoTop(RouteTable.Home); await Task.Delay(300);
                }
                Log("DONE go"); return;
            }
            if (id.StartsWith("title:"))
            {
                shell.Go(RouteTable.Title, id.Substring(6)); await Task.Delay(6000);
                Log("title page: " + Words((Windows.UI.Xaml.DependencyObject)shell.ContentHost.Content));
                Log("DONE title"); return;
            }
            Log("home shown, pressing play on " + id);
            shell.Go(RouteTable.Player, id);
            for (var i = 0; i < 12; i++) { await Task.Delay(1000); Log("alive " + i); }
            shell.GoBack();
            await Task.Delay(3000);
            Log("DONE left the player, still alive");
        }

        static string Words(Windows.UI.Xaml.DependencyObject o)
        {
            var t = o as Windows.UI.Xaml.Controls.TextBlock;
            var s = t == null ? "" : t.Text + " | ";
            for (var i = 0; i < Windows.UI.Xaml.Media.VisualTreeHelper.GetChildrenCount(o); i++) s += Words(Windows.UI.Xaml.Media.VisualTreeHelper.GetChild(o, i));
            return s;
        }

        static void Log(string s) => File.AppendAllText(Path.Combine(ApplicationData.Current.LocalFolder.Path, "smoke.log"), DateTime.UtcNow.ToString("HH:mm:ss.fff ") + s + "\n");
    }
}
