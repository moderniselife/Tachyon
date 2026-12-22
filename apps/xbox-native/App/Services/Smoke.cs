// Throw-away branch only: opens every screen against a made-up server, photographs it, looks for things that spill over or are cut
// off, and walks it with the D-pad.
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices.WindowsRuntime;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.XboxNative.Shell;
using Windows.Graphics.Imaging;
using Windows.Storage;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Automation;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Media.Imaging;

namespace Tachyon.XboxNative.Services
{
    static class Smoke
    {
        public static bool Run(ShellPage shell)
        {
            if (!File.Exists(Path.Combine(ApplicationData.Current.LocalFolder.Path, "case.txt"))) return false;
            AppSession.Start();
            AppSession.PickedThisLaunch = true;
            AppSession.StartChecked = true;
            var p = new Profile { Id = "1", Name = "Test" };
            AppSession.Store.JoinServer("http://127.0.0.1:8790", new LoginResponse { Token = "t", User = new User { Id = "1", Name = "test" }, Profiles = new List<Profile> { p } });
            AppSession.Store.SetProfile("1");
            var _ = Go(shell);
            return true;
        }

        static async Task Go(ShellPage shell)
        {
            try
            {
                Application.Current.Suspending += (x, y) => Log("SUSPENDED by Windows");
                var keep = new Windows.ApplicationModel.ExtendedExecution.ExtendedExecutionSession { Reason = Windows.ApplicationModel.ExtendedExecution.ExtendedExecutionReason.Unspecified };
                Log("keep running: " + await keep.RequestExtensionAsync());
                Windows.UI.ViewManagement.ApplicationView.GetForCurrentView().TryEnterFullScreenMode();
                await Task.Delay(1500);
                Log("window " + Window.Current.Bounds + " scale " + Windows.Graphics.Display.DisplayInformation.GetForCurrentView().RawPixelsPerViewPixel);
                shell.SetProfile("Test");
                shell.GoTop(RouteTable.Home);
                try { await (Task)typeof(ShellPage).GetMethod("LoadFeaturesAsync").Invoke(shell, null); } catch (Exception e) { Log("features: " + e.Message); }
                await Task.Delay(5000);
                await Look(shell, "home", 14);
                foreach (var c in new[] { "title|6134|film", "title|7000|show", "library|2|library", "newhot||newhot", "watchlist||mylist", "browse||browse", "search||search", "settings||settings", "live||live", "requests||requests", "collections||collections", "downloads||downloads", "tmdb|movie:603|request" })
                {
                    var b = c.Split('|');
                    if (b[0] == "title" || b[0] == "tmdb") { shell.GoTop(RouteTable.Home); await Task.Delay(1200); shell.Go(b[0], b[1]); }
                    else shell.GoTop(b[0], b[1].Length == 0 ? null : b[1]);
                    await Task.Delay(4500);
                    await Look(shell, b[2], 9);
                }
                Log("DONE");
            }
            catch (Exception e) { Log("HARNESS " + e); }
        }

        static async Task Look(ShellPage shell, string name, int downs)
        {
            await Shot(shell, name + "-1");
            Spills(shell, name);
            // the D-pad: what each Down lands on, and how long the app takes to move
            var path = new List<string>(); double worst = 0, total = 0; var n = 0;
            for (var i = 0; i < downs; i++)
            {
                var before = FocusManager.GetFocusedElement();
                var t = System.Diagnostics.Stopwatch.StartNew();
                var moved = FocusManager.TryMoveFocus(FocusNavigationDirection.Down);
                (Window.Current.Content as UIElement).UpdateLayout();
                var ms = t.Elapsed.TotalMilliseconds; total += ms; n++; worst = Math.Max(worst, ms);
                var now = FocusManager.GetFocusedElement();
                path.Add(Name(now));
                if (!moved || ReferenceEquals(before, now)) break;
                await Task.Delay(60);
                var early = Top(now, shell);
                await Task.Delay(500);
                var late = Top(now, shell);
                if (Math.Abs(early - late) > 2) Log("GLIDE " + name + ": " + Name(now) + " at " + (int)early + " after 60 ms, " + (int)late + " at rest");
                if (late < 0 || late + ((FrameworkElement)now).ActualHeight > shell.ActualHeight) Log("HALF OFF " + name + ": " + Name(now) + " at " + (int)late);
                if (i == 3) await Shot(shell, name + "-2");
                if (i == 8) await Shot(shell, name + "-3");
            }
            await Shot(shell, name + "-9");
            if (name == "home")
            {
                var held = System.Diagnostics.Stopwatch.StartNew(); var last = "";
                for (var i = 0; i < 24; i++) { FocusManager.TryMoveFocus(FocusNavigationDirection.Right); await Task.Delay(40); last = Name(FocusManager.GetFocusedElement()); }
                await Task.Delay(400);
                Log("RIGHT x24 in " + held.ElapsedMilliseconds + " ms: ends on " + last);
                await Shot(shell, "home-right");
            }
            Log("DPAD " + name + " avg " + (total / Math.Max(1, n)).ToString("0.0") + " ms, worst " + worst.ToString("0.0") + " ms: " + string.Join("  >  ", path));
            Spills(shell, name + " (scrolled)");
            Log("COUNT " + name + ": " + Count(shell) + " elements, " + (Windows.System.MemoryManager.AppMemoryUsage >> 20) + " MB");
        }

        static double Top(object o, FrameworkElement root) => o is FrameworkElement f ? f.TransformToVisual(root).TransformPoint(new Windows.Foundation.Point(0, 0)).Y : 0;

        static string Name(object o)
        {
            var c = o as Control;
            if (c == null) return "nothing";
            var s = AutomationProperties.GetName(c);
            if (string.IsNullOrEmpty(s)) s = Words(c);
            return "[" + (s.Length > 34 ? s.Substring(0, 34) : s) + "]";
        }

        static string Words(DependencyObject o)
        {
            var t = o as TextBlock;
            var s = t == null || t.Text.Length == 0 ? "" : t.Text + " ";
            for (var i = 0; i < VisualTreeHelper.GetChildrenCount(o); i++) s += Words(VisualTreeHelper.GetChild(o, i));
            return s;
        }

        static int Count(DependencyObject o)
        {
            var n = 1;
            for (var i = 0; i < VisualTreeHelper.GetChildrenCount(o); i++) n += Count(VisualTreeHelper.GetChild(o, i));
            return n;
        }

        static void Spills(FrameworkElement root, string page)
        {
            var said = new HashSet<string>();
            Walk(root, root, page, false, said);
        }

        static void Walk(DependencyObject o, FrameworkElement root, string page, bool sideways, HashSet<string> said)
        {
            var fe = o as FrameworkElement;
            if (fe != null && (fe.Visibility == Visibility.Collapsed || fe.Opacity == 0)) return;
            var sv = o as ScrollViewer;
            if (sv != null && sv.HorizontalScrollMode != ScrollMode.Disabled && sv.HorizontalScrollBarVisibility != ScrollBarVisibility.Disabled) sideways = true;
            if (fe != null && fe.ActualWidth > 0 && (o is TextBlock || o is Control))
            {
                var r = fe.TransformToVisual(root).TransformBounds(new Windows.Foundation.Rect(0, 0, fe.ActualWidth, fe.ActualHeight));
                var label = fe.GetType().Name + " \"" + (Words(fe).Length > 50 ? Words(fe).Substring(0, 50) : Words(fe)).Trim() + "\"";
                if (!sideways && (r.Right > root.ActualWidth + 1 || r.Left < -1) && said.Add("x" + label)) Log("SPILL " + page + ": " + label + " x " + (int)r.Left + " to " + (int)r.Right + " of " + (int)root.ActualWidth);
                var tb = o as TextBlock;
                if (tb != null)
                {
                    if (tb.IsTextTrimmed && said.Add("t" + label)) Log("CUT " + page + ": " + label + " (" + (int)r.Width + " wide)");
                    // taller or wider than the box it sits in
                    var parent = VisualTreeHelper.GetParent(tb) as FrameworkElement;
                    while (parent != null && !(parent is Button) && !(parent is Windows.UI.Xaml.Controls.Primitives.ToggleButton) && !(parent is Page)) parent = VisualTreeHelper.GetParent(parent) as FrameworkElement;
                    if (parent != null && !(parent is Page))
                    {
                        var b = parent.TransformToVisual(root).TransformBounds(new Windows.Foundation.Rect(0, 0, parent.ActualWidth, parent.ActualHeight));
                        if ((r.Right > b.Right + 1 || r.Left < b.Left - 1 || r.Bottom > b.Bottom + 1 || r.Top < b.Top - 1) && said.Add("b" + label))
                            Log("OUTSIDE ITS BUTTON " + page + ": " + label + " text " + (int)r.Left + "," + (int)r.Top + " " + (int)r.Width + "x" + (int)r.Height + " button " + (int)b.Left + "," + (int)b.Top + " " + (int)b.Width + "x" + (int)b.Height);
                    }
                }
            }
            var stop = o as Control;
            if (stop != null && stop.IsTabStop && stop.IsEnabled && stop.ActualWidth > 0 && (o is Button || o is Windows.UI.Xaml.Controls.Primitives.ToggleButton))
            {
                var r = stop.TransformToVisual(root).TransformBounds(new Windows.Foundation.Rect(-8, -8, stop.ActualWidth + 16, stop.ActualHeight + 16));
                for (var up = VisualTreeHelper.GetParent(o); up != null; up = VisualTreeHelper.GetParent(up))
                {
                    var box = up as ScrollViewer;
                    if (box == null) continue;
                    var b = box.TransformToVisual(root).TransformBounds(new Windows.Foundation.Rect(0, 0, box.ActualWidth, box.ActualHeight));
                    if (box.HorizontalScrollMode != ScrollMode.Disabled && box.VerticalScrollMode == ScrollMode.Disabled && (r.Top < b.Top - 1 || r.Bottom > b.Bottom + 1) || box.HorizontalOffset == 0 && r.Left < b.Left - 1)
                        if (said.Add("r" + Name(o))) Log("OUTLINE CUT " + page + ": " + Name(o) + " " + (int)r.Left + "," + (int)r.Top + " to " + (int)r.Bottom + " in " + (int)b.Left + "," + (int)b.Top + " to " + (int)b.Bottom);
                    break;
                }
            }
            for (var i = 0; i < VisualTreeHelper.GetChildrenCount(o); i++) Walk(VisualTreeHelper.GetChild(o, i), root, page, sideways, said);
        }

        static async Task Shot(FrameworkElement root, string name)
        {
            try
            {
                var rtb = new RenderTargetBitmap();
                await rtb.RenderAsync(root);
                var px = await rtb.GetPixelsAsync();
                var file = await ApplicationData.Current.LocalFolder.CreateFileAsync("shot-" + name + ".jpg", CreationCollisionOption.ReplaceExisting);
                using (var s = await file.OpenAsync(FileAccessMode.ReadWrite))
                {
                    var enc = await BitmapEncoder.CreateAsync(BitmapEncoder.JpegEncoderId, s);
                    enc.SetPixelData(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Ignore, (uint)rtb.PixelWidth, (uint)rtb.PixelHeight, 96, 96, px.ToArray());
                    await enc.FlushAsync();
                }
            }
            catch (Exception e) { Log("no photo of " + name + ": " + e.Message); }
        }

        static void Log(string s) => File.AppendAllText(Path.Combine(ApplicationData.Current.LocalFolder.Path, "smoke.log"), DateTime.UtcNow.ToString("HH:mm:ss.fff ") + s + "\n");
    }
}
