// "Test playback connection": a panel that checks this device's connection to Tachyon and Tachyon's connection to where a title
// is stored, and says which one is slow. Opened from the title page's More menu and the player's chips.
// UNVERIFIED locally: UWP builds only in CI.
using System;
using Tachyon.Core;
using Windows.UI.Core;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.Player.Controls
{
    public sealed class ConnectionPanel
    {
        readonly ConnectionTestVm vm;
        readonly string titleId;
        readonly StackPanel body = new StackPanel { Spacing = 16 };
        PlayerSheet sheet;

        ConnectionPanel(ConnectionTestVm vm, string titleId)
        {
            this.vm = vm; this.titleId = titleId;
            Build();
        }

        /// <summary>Opens the panel and starts the test at once.</summary>
        public static ConnectionPanel Show(ApiClient api, string titleId, Action closed)
        {
            var vm = new ConnectionTestVm(api);
            var p = new ConnectionPanel(vm, titleId);
            vm.PropertyChanged += (s, e) => { var _ = p.body.Dispatcher.RunAsync(CoreDispatcherPriority.Normal, p.Build); };
            p.sheet = PlayerSheet.Show("Test playback connection", p.body, 760, null, () => { vm.Cancel(); if (closed != null) closed(); });
            var run = vm.StartAsync(titleId);
            return p;
        }

        void Build()
        {
            body.Children.Clear();
            var intro = Kit.Text("Checks your connection to Tachyon and Tachyon's connection to where this is stored, and tells you which one is slow. It takes about 15 seconds and does not start playback.", 24, "Ink2Brush");
            intro.TextWrapping = TextWrapping.Wrap; intro.TextTrimming = TextTrimming.None;
            body.Children.Add(intro);
            switch (vm.State)
            {
                case ConnectionTestVm.Phase.Running:
                    body.Children.Add(Kit.Text(vm.Line, 24, "Ink2Brush"));
                    break;
                case ConnectionTestVm.Phase.Failed:
                    var err = Kit.Text(vm.Error ?? "", 24, "InkBrush");
                    err.TextWrapping = TextWrapping.Wrap; err.TextTrimming = TextTrimming.None;
                    body.Children.Add(err);
                    break;
                case ConnectionTestVm.Phase.Done:
                    var verdict = Kit.Text(vm.Result.Verdict.Text, 28, "InkBrush", true);
                    verdict.TextWrapping = TextWrapping.Wrap; verdict.TextTrimming = TextTrimming.None;
                    body.Children.Add(verdict);
                    foreach (var line in ConnectionLogic.Lines(vm.Result))
                    {
                        var row = new StackPanel { Spacing = 2 };
                        row.Children.Add(Kit.Text(line.Key, 20, "Ink2Brush"));
                        var value = Kit.Text(line.Value, 24);
                        value.TextWrapping = TextWrapping.Wrap; value.TextTrimming = TextTrimming.None;
                        row.Children.Add(value);
                        body.Children.Add(row);
                    }
                    break;
            }
            var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
            if (vm.State != ConnectionTestVm.Phase.Running)
            {
                var again = Kit.Primary(vm.State == ConnectionTestVm.Phase.Idle ? "Start the test" : "Test again");
                again.Click += (s, e) => { var _ = vm.StartAsync(titleId); };
                buttons.Children.Add(again);
            }
            var close = Kit.Button("Close");
            close.Click += (s, e) => { if (sheet != null) sheet.Close(); };
            buttons.Children.Add(close);
            body.Children.Add(buttons);
            if (sheet != null && vm.State != ConnectionTestVm.Phase.Running)
            {
                var first = Windows.UI.Xaml.Input.FocusManager.FindFirstFocusableElement(body) as Control;
                if (first != null) first.Focus(FocusState.Programmatic);
            }
        }
    }
}
