using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Services;
using Windows.System;
using Windows.UI.Core;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Controls.Primitives;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.Home
{
    /// <summary>
    /// "Categories": every way into the library, grouped, with a kind switch (Everything, Shows, Movies) and a box to find
    /// one (CategorySheet in Android's Categories.kt). A full-screen sheet; B, Esc or Done close it. A pick closes it and
    /// is handed to <c>onPick</c>.
    /// </summary>
    static class CategorySheet
    {
        /// <param name="onPick">Home: a pick closes the sheet and opens that category.</param>
        /// <param name="kind">Which titles the counts are for (all, shows, movies).</param>
        /// <param name="isOn">Films, Shows and Search: tells which ids are ticked. With <paramref name="onToggle"/> a pick ticks it and the sheet stays open.</param>
        public static async Task ShowAsync(Action<string> onPick, string kind = "all", Func<string, bool> isOn = null, Action<string> onToggle = null)
        {
            var pickMode = onToggle != null;
            var vm = new CategorySheetVm(AppSession.Api);
            if (kind != "all") vm.SetKind(kind);
            var window = Window.Current.Bounds;
            var dialog = new ContentDialog
            {
                Background = Solid(0xFF15161C),
                Foreground = (Brush)Application.Current.Resources["InkBrush"],
                FontFamily = (FontFamily)Application.Current.Resources["GeistFont"],
                CornerRadius = new CornerRadius(0),
                Padding = new Thickness(0),
                BorderThickness = new Thickness(0),
            };
            dialog.Resources["ContentDialogMaxWidth"] = 4000.0;
            dialog.Resources["ContentDialogMaxHeight"] = 4000.0;
            dialog.Resources["ContentDialogMinWidth"] = 0.0;

            var groupsHost = new StackPanel { Spacing = 52, Padding = new Thickness(96, 4, 96, 80) };
            var message = new TextBlock { FontSize = 30, Foreground = (Brush)Application.Current.Resources["Ink2Brush"], Margin = new Thickness(0, 8, 0, 0) };
            var kinds = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
            var find = new TextBox { PlaceholderText = "Find a category: heist, '90s, Korean…", FontSize = 28, MinHeight = 64, MaxWidth = 960, HorizontalAlignment = HorizontalAlignment.Left, IsSpellCheckEnabled = false };
            var spinner = new Spinner { Height = 240, Visibility = Visibility.Collapsed };
            var error = new ErrorView { Visibility = Visibility.Collapsed, Height = 320 };

            string picked = null;
            void Choose(string id)
            {
                if (pickMode) { onToggle(id); Render(); return; }
                picked = id; dialog.Hide();
            }
            void Render() { if (vm.Searching) RenderSearch(); else if (vm.Trail.Count > 0) RenderLevel(); else RenderGroups(); }

            // A category: its button (opens the page, or ticks it) and, when it has sub-categories, a button that goes in.
            FrameworkElement MakeItem(CategoryRef c, bool plain, IList<string> path = null)
            {
                var on = isOn != null && isOn(c.Id);
                var content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
                if (path != null && path.Count > 0)
                    content.Children.Add(new TextBlock { Text = string.Join(" › ", path) + " ›", FontSize = 24, VerticalAlignment = VerticalAlignment.Center, Foreground = new SolidColorBrush(Windows.UI.Color.FromArgb(0x8C, 0xF2, 0xF3, 0xF5)) });
                content.Children.Add(new TextBlock { Text = (on ? "✓ " : "") + c.Name, FontSize = 30, FontWeight = Windows.UI.Text.FontWeights.Medium, VerticalAlignment = VerticalAlignment.Center });
                if (!plain)
                    content.Children.Add(new TextBlock { Text = CategoryText.ShortCount(c.Count), FontSize = 26, VerticalAlignment = VerticalAlignment.Center, Foreground = new SolidColorBrush(Windows.UI.Color.FromArgb(0x8C, 0xF2, 0xF3, 0xF5)) });
                var button = new Button { Style = (Style)Application.Current.Resources["TButtonStyle"], Content = content, Padding = new Thickness(36, 0, 36, 0) };
                var id = c.Id;
                button.Click += (s, e) => Choose(id);
                Windows.UI.Xaml.Automation.AutomationProperties.SetName(button, (path != null && path.Count > 0 ? string.Join(", ", path) + ", " : "") + (plain ? c.Name : c.Name + ", " + c.Count + " titles") + (on ? ", picked" : ""));
                if (!c.HasChildren) return button;
                var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4 };
                row.Children.Add(button);
                var into = new Button { Style = (Style)Application.Current.Resources["TButtonStyle"], Content = new TextBlock { Text = "›", FontSize = 34, FontWeight = Windows.UI.Text.FontWeights.Bold }, Padding = new Thickness(24, 0, 24, 0) };
                Windows.UI.Xaml.Automation.AutomationProperties.SetName(into, "Sub-categories of " + c.Name);
                var name = c.Name;
                into.Click += async (s, e) => { find.Text = ""; await vm.OpenAsync(id, name); };
                row.Children.Add(into);
                return row;
            }

            void Crumbs(Panel host)
            {
                var bar = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
                var top = new Button { Style = (Style)Application.Current.Resources["TextButtonStyle"], Content = "All categories" };
                top.Click += async (s, e) => await vm.GoToAsync(0);
                bar.Children.Add(top);
                for (var i = 0; i < vm.Trail.Count; i++)
                {
                    var depth = i + 1;
                    bar.Children.Add(new TextBlock { Text = "›", FontSize = 30, VerticalAlignment = VerticalAlignment.Center });
                    var b = new Button { Style = (Style)Application.Current.Resources["TextButtonStyle"], Content = vm.Trail[i].Value };
                    b.Click += async (s, e) => await vm.GoToAsync(depth);
                    bar.Children.Add(b);
                }
                host.Children.Add(bar);
            }

            void RenderLevel()
            {
                groupsHost.Children.Clear();
                spinner.Visibility = vm.LevelLoading ? Visibility.Visible : Visibility.Collapsed;
                error.Visibility = Visibility.Collapsed;
                message.Visibility = Visibility.Collapsed;
                Crumbs(groupsHost);
                if (vm.LevelLoading) return;
                if (vm.LevelError != null) { message.Text = vm.LevelError; message.Visibility = Visibility.Visible; return; }
                var here = vm.Trail[vm.Trail.Count - 1];
                var flow = new FlowPanel { HorizontalGap = 16, VerticalGap = 16 };
                flow.Children.Add(MakeItem(new CategoryRef { Id = here.Key, Name = "All of " + here.Value, Count = vm.AllOfCount }, false));
                foreach (var n in vm.Level) flow.Children.Add(MakeItem(n.Ref(), false));
                groupsHost.Children.Add(flow);
                if (vm.Level.Count == 0) groupsHost.Children.Add(new TextBlock { Text = "Nothing narrower than this yet.", FontSize = 28, Foreground = (Brush)Application.Current.Resources["Ink2Brush"] });
                if (vm.Next != null)
                {
                    var more = new Button { Style = (Style)Application.Current.Resources["TButtonStyle"], Content = "Show more", HorizontalAlignment = HorizontalAlignment.Left, Padding = new Thickness(36, 0, 36, 0) };
                    more.Click += async (s, e) => await vm.MoreAsync();
                    groupsHost.Children.Add(more);
                }
            }

            void RenderSearch()
            {
                groupsHost.Children.Clear();
                error.Visibility = Visibility.Collapsed;
                message.Visibility = Visibility.Collapsed;
                spinner.Visibility = vm.Found == null ? Visibility.Visible : Visibility.Collapsed;
                if (vm.Found == null) return;
                if (vm.Found.Count == 0) { message.Text = "No category matches “" + vm.Find + "”."; message.Visibility = Visibility.Visible; return; }
                var flow = new FlowPanel { HorizontalGap = 16, VerticalGap = 16 };
                foreach (var n in vm.Found) flow.Children.Add(MakeItem(n.Ref(), false, n.Path));
                groupsHost.Children.Add(flow);
            }

            void RenderKinds()
            {
                if (kinds.Children.Count == 0)
                {
                    foreach (var kv in CategorySheetVm.Kinds)
                    {
                        var key = kv.Key;
                        var chip = new ToggleButton { Style = (Style)Application.Current.Resources["ChipStyle"], Content = kv.Value, Tag = key };
                        chip.Click += async (s, e) => { await vm.LoadAsync(key); };
                        kinds.Children.Add(chip);
                    }
                }
                foreach (ToggleButton chip in kinds.Children) chip.IsChecked = (string)chip.Tag == vm.Kind;
            }

            void RenderGroups()
            {
                groupsHost.Children.Clear();
                spinner.Visibility = vm.State == HomeLoad.Loading ? Visibility.Visible : Visibility.Collapsed;
                error.Visibility = vm.State == HomeLoad.Failed ? Visibility.Visible : Visibility.Collapsed;
                if (vm.State == HomeLoad.Failed) error.Message = vm.Error ?? "Something went wrong.";
                message.Visibility = Visibility.Collapsed;
                if (vm.State != HomeLoad.Ready) return;
                var groups = vm.Groups;
                if (groups.Count == 0)
                {
                    message.Text = "Nothing here yet.";
                    message.Visibility = Visibility.Visible;
                }
                foreach (var g in groups)
                {
                    var section = new StackPanel { Spacing = 20 };
                    var heading = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 24 };
                    heading.Children.Add(new TextBlock
                    {
                        Text = g.Name, FontSize = 32, FontWeight = Windows.UI.Text.FontWeights.SemiBold, VerticalAlignment = VerticalAlignment.Center,
                        Foreground = new SolidColorBrush(Windows.UI.Color.FromArgb(0x9E, 0xF2, 0xF3, 0xF5)),
                    });
                    if (g.Id == "topics" || g.Id == "decades")
                    {
                        var gid = g.Id; var gname = g.Name;
                        var all = new Button { Style = (Style)Application.Current.Resources["TextButtonStyle"], Content = "See all" };
                        all.Click += async (s, e) => await vm.OpenAsync(gid, gname);
                        heading.Children.Add(all);
                    }
                    section.Children.Add(heading);
                    var flow = new FlowPanel { HorizontalGap = 16, VerticalGap = 16 };
                    foreach (var c in g.Items) flow.Children.Add(MakeItem(c, !CategorySheetVm.ShowsCount(g)));
                    section.Children.Add(flow);
                    groupsHost.Children.Add(section);
                }
            }

            vm.PropertyChanged += (s, e) =>
            {
                var _ = dialog.Dispatcher.RunAsync(CoreDispatcherPriority.Normal, () =>
                {
                    if (e.PropertyName == nameof(CategorySheetVm.Kind)) RenderKinds();
                    else if (e.PropertyName == nameof(CategorySheetVm.State) || e.PropertyName == nameof(CategorySheetVm.Groups)) Render();
                });
            };
            vm.TreeChanged += () => { var _ = dialog.Dispatcher.RunAsync(CoreDispatcherPriority.Normal, Render); };
            find.TextChanged += async (s, e) => { vm.Find = find.Text; Render(); await vm.SearchAsync(); };
            error.Retry += async (s, e) => await vm.LoadAsync();

            var done = new Button { Style = (Style)Application.Current.Resources["TextButtonStyle"], Content = pickMode ? "Done" : "Close", HorizontalAlignment = HorizontalAlignment.Right };
            done.Click += (s, e) => dialog.Hide();

            var header = new Grid { Margin = new Thickness(96, 40, 96, 0) };
            header.Children.Add(new TextBlock
            {
                Text = "Categories", FontSize = 68, FontWeight = Windows.UI.Text.FontWeights.Bold, CharacterSpacing = -30,
                Foreground = (Brush)Application.Current.Resources["InkBrush"], VerticalAlignment = VerticalAlignment.Center,
            });
            header.Children.Add(done);

            var controls = new StackPanel { Spacing = 24, Margin = new Thickness(96, 24, 96, 24) };
            controls.Children.Add(kinds);
            controls.Children.Add(find);

            var list = new StackPanel();
            list.Children.Add(groupsHost);
            list.Children.Add(message);
            list.Children.Add(spinner);
            list.Children.Add(error);
            message.Margin = new Thickness(96, 8, 96, 0);
            var scroller = new ScrollViewer { Style = (Style)Application.Current.Resources["PageScrollerStyle"], Content = list };

            var root = new Grid { Width = window.Width, Height = Math.Max(400, window.Height - 56) };
            root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
            Grid.SetRow(header, 0); Grid.SetRow(controls, 1); Grid.SetRow(scroller, 2);
            root.Children.Add(header); root.Children.Add(controls); root.Children.Add(scroller);
            root.PreviewKeyDown += (s, e) =>
            {
                if (e.Key == VirtualKey.GamepadB || (e.Key == VirtualKey.Escape && !(FocusManager.GetFocusedElement() is TextBox)))
                {
                    e.Handled = true;
                    // B goes back up a level first, and closes at the top
                    if (vm.Trail.Count > 0 && !vm.Searching) { var _ = vm.GoToAsync(vm.Trail.Count - 1); }
                    else dialog.Hide();
                }
            };
            dialog.Content = root;

            RenderKinds();
            Render();
            dialog.Opened += async (s, e) =>
            {
                (kinds.Children.Count > 0 ? kinds.Children[0] as Control : null)?.Focus(FocusState.Programmatic);
                await vm.LoadAsync();
            };
            await dialog.ShowAsync();
            if (picked != null) onPick(picked);
        }

        static Brush Solid(uint argb) =>
            new SolidColorBrush(Windows.UI.Color.FromArgb((byte)(argb >> 24), (byte)(argb >> 16), (byte)(argb >> 8), (byte)argb));
    }
}
