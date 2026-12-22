using System;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.MusicScreens
{
    /// <summary>
    /// One music playlist (MusicPlaylistPage in the web app): Play and Shuffle, Rename and Delete, the tracks in order (press one to
    /// play from there; Up, Down and Remove beside it), a plain row for the songs still on their way (it refreshes about every 5 s
    /// while any are), and, for an imported playlist, its progress, sync choice and the songs that weren't found.
    /// The music plays through the same player as albums. The parameter is the playlist id.
    /// </summary>
    public sealed partial class MusicPlaylistPage : Page
    {
        readonly StackPanel body = new StackPanel { Spacing = 20, Padding = new Thickness(0, 24, 0, 120) };
        readonly RequestUi.FocusKeeper focus = new RequestUi.FocusKeeper();
        readonly DispatcherTimer poll = new DispatcherTimer { Interval = TimeSpan.FromSeconds(5) };
        MusicPlaylistVm vm;
        bool focusedOnce;

        public MusicPlaylistPage()
        {
            NavigationCacheMode = NavigationCacheMode.Disabled;
            Content = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle"), Content = body };
            poll.Tick += (s, e) => { if (vm != null) _ = vm.PollAsync(); };
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            Detach();
            vm = new MusicPlaylistVm(AppSession.Api, e.Parameter as string);
            vm.PropertyChanged += OnVm;
            vm.Import.PropertyChanged += OnVm;
            focusedOnce = false;
            Render();
            _ = vm.StartAsync();
            poll.Start();
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e) => Detach();

        void Detach()
        {
            poll.Stop();
            if (vm == null) return;
            vm.PropertyChanged -= OnVm;
            vm.Import.PropertyChanged -= OnVm;
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        async void Play(bool shuffle, string trackId = null)
        {
            var problem = await MusicPlayer.Instance.PlayPlaylistAsync(vm.PlaylistId, shuffle, trackId);
            if (problem != null) await TDialog.ConfirmAsync("Can't play this", problem, "OK", "Close");
        }

        async void OnRename()
        {
            var name = await TDialog.PromptAsync("Rename playlist", "What should it be called?", vm.Detail?.Name ?? "Playlist name", "Rename", "Cancel");
            if (!string.IsNullOrWhiteSpace(name)) await vm.RenameAsync(name);
        }

        async void OnDelete()
        {
            var name = vm.Detail?.Name ?? "this playlist";
            if (!await TDialog.ConfirmAsync("Delete playlist", "Delete \"" + name + "\"? The songs stay in your library.", "Delete", "Keep it")) return;
            if (await vm.DeleteAsync()) ShellPage.Current?.GoBack();
        }

        void Render()
        {
            var keep = focus.Current();
            focus.Clear();
            body.Children.Clear();
            var d = vm.Detail;
            if (d == null)
            {
                if (vm.Error != null)
                {
                    var view = new ErrorView { Message = vm.Error, Height = 240, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
                    view.Retry += (s, e) => _ = vm.StartAsync();
                    body.Children.Add(view);
                }
                else body.Children.Add(new Grid { Height = 200, Children = { new Spinner() } });
                return;
            }

            var head = new Grid { ColumnSpacing = 32, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            head.Children.Add(MusicUi.Cover(CardItem.Media(MusicPlaylistLogic.Cover(d.Covers), 480), null, d.Name, 240));
            var text = new StackPanel { Spacing = 10, VerticalAlignment = VerticalAlignment.Bottom };
            text.Children.Add(new TextBlock { Text = d.Name, Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), TextWrapping = TextWrapping.WrapWholeWords, MaxLines = 2 });
            text.Children.Add(new TextBlock { Text = MusicPlaylistLogic.Meta(d), Style = RequestUi.Res<Style>("MetaStyle") });
            var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, Margin = new Thickness(0, 8, 0, 0) };
            var has = d.Items.Count > 0;
            var play = RequestUi.Pill("Play", () => Play(false), true, has);
            var shuffle = RequestUi.Pill("Shuffle", () => Play(true), false, has);
            var rename = RequestUi.Pill("Rename", OnRename, false);
            var del = RequestUi.Pill("Delete", OnDelete, false);
            focus.Reg("play", play); focus.Reg("shuffle", shuffle); focus.Reg("rename", rename); focus.Reg("delete", del);
            foreach (var b in new[] { play, shuffle, rename, del }) buttons.Children.Add(b);
            text.Children.Add(buttons);
            Grid.SetColumn(text, 1);
            head.Children.Add(text);
            body.Children.Add(head);
            if (vm.Error != null) body.Children.Add(RequestUi.Note(vm.Error));

            var info = vm.ImportInfo;
            if (info != null) body.Children.Add(MusicBookUi.ImportCard(vm.Import, info, focus, false));

            if (!has && d.Waiting == 0) body.Children.Add(RequestUi.Note(MusicPlaylistLogic.EmptyPlaylist));
            for (var i = 0; i < d.Items.Count; i++) body.Children.Add(Entry(d, i));

            var waiting = MusicPlaylistLogic.WaitingText(d.Waiting);
            if (waiting != null)
            {
                var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, Margin = new Thickness(RequestUi.Gutter, 8, RequestUi.Gutter, 0) };
                row.Children.Add(new ProgressRing { IsActive = true, Width = 40, Height = 40 });
                row.Children.Add(new TextBlock { Text = waiting, Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("Ink2Brush"), TextWrapping = TextWrapping.WrapWholeWords, VerticalAlignment = VerticalAlignment.Center, MaxWidth = 1300 });
                body.Children.Add(row);
            }

            if (keep != null) { var idle = Dispatcher.RunIdleAsync(a => { if (!focus.Restore(keep)) focus.FocusFirst(); }); }
            else if (!focusedOnce)
            {
                focusedOnce = true;
                var idle = Dispatcher.RunIdleAsync(a => { if (!focus.Restore(has ? "play" : "rename")) focus.FocusFirst(); });
            }
        }

        FrameworkElement Entry(MusicPlaylistDetail d, int index)
        {
            var t = d.Items[index];
            var text = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(new TextBlock
            {
                Text = t.Title, Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"),
                TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis,
            });
            var line = string.Join(" · ", new[] { t.Artist, t.Album }.Where(s => !string.IsNullOrWhiteSpace(s)));
            text.Children.Add(new TextBlock { Text = line, Style = RequestUi.Res<Style>("MetaStyle"), TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis });

            var inner = new Grid { ColumnSpacing = 24, Padding = new Thickness(8, 4, 8, 4) };
            inner.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(56) });
            inner.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            inner.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            inner.Children.Add(new TextBlock { Text = (index + 1).ToString(System.Globalization.CultureInfo.InvariantCulture), Style = RequestUi.Res<Style>("MetaStyle"), VerticalAlignment = VerticalAlignment.Center });
            Grid.SetColumn(text, 1);
            inner.Children.Add(text);
            if (t.DurationMs.HasValue)
            {
                var time = new TextBlock { Text = Tachyon.Core.PlayerUi.PlayerClock.Format(t.DurationMs.Value), Style = RequestUi.Res<Style>("MetaStyle"), VerticalAlignment = VerticalAlignment.Center };
                Grid.SetColumn(time, 2);
                inner.Children.Add(time);
            }
            var hit = new Button { Style = RequestUi.Res<Style>("CardButtonStyle"), Content = inner, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch };
            var trackId = t.Id;
            var itemId = t.ItemId;
            hit.Click += (s, e) => Play(false, trackId);
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(hit, t.Title);
            focus.Reg("item:" + itemId, hit);

            var up = RequestUi.Pill("Up", () => _ = vm.MoveAsync(itemId, -1), false, index > 0);
            var down = RequestUi.Pill("Down", () => _ = vm.MoveAsync(itemId, 1), false, index < d.Items.Count - 1);
            var remove = RequestUi.Pill("Remove", () => _ = vm.RemoveAsync(itemId), false);
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(up, "Move " + t.Title + " up");
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(down, "Move " + t.Title + " down");
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(remove, "Remove " + t.Title);
            focus.Reg("up:" + itemId, up); focus.Reg("down:" + itemId, down); focus.Reg("rm:" + itemId, remove);

            var row = new Grid { ColumnSpacing = 12, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.Children.Add(hit);
            var col = 1;
            foreach (var b in new[] { up, down, remove })
            {
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                Grid.SetColumn(b, col++);
                row.Children.Add(b);
            }
            return row;
        }
    }
}
