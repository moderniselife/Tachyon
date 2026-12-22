using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Player;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.ListScreens
{
    /// <summary>
    /// One playlist (PlaylistScreen in Android's Screens2.kt): Play all and Shuffle, its entries (press one to play from there),
    /// Remove on each, and Delete. The parameter is the playlist's id.
    /// </summary>
    public sealed partial class PlaylistPage : Page
    {
        readonly StackPanel body = new StackPanel { Spacing = 20, Padding = new Thickness(0, 24, 0, 120) };
        readonly RequestUi.FocusKeeper focus = new RequestUi.FocusKeeper();
        PlaylistVm vm;
        bool focusedOnce;

        public PlaylistPage()
        {
            NavigationCacheMode = NavigationCacheMode.Disabled;
            Content = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle"), Content = body };
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            Detach();
            vm = new PlaylistVm(AppSession.Api, e.Parameter as string);
            vm.PropertyChanged += OnVm;
            focusedOnce = false;
            Render();
            _ = vm.StartAsync();
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e) => Detach();

        void Detach()
        {
            if (vm != null) vm.PropertyChanged -= OnVm;
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        void Play(bool shuffle, string itemId = null) =>
            ShellPage.Current?.Go(RouteTable.Player, new PlayerArgs { Queue = vm.Queue(shuffle, itemId) });

        async void OnDelete()
        {
            var name = vm.Detail?.Name ?? "this playlist";
            if (!await TDialog.ConfirmAsync("Delete playlist", "Delete \"" + name + "\"? The titles in it stay in your library.", "Delete", "Keep it")) return;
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

            var head = new StackPanel { Spacing = 8, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            head.Children.Add(new TextBlock { Text = d.Name, Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush") });
            head.Children.Add(new TextBlock { Text = ListsLogic.PlaylistLine(d.Count, d.DurationMs), Style = RequestUi.Res<Style>("MetaStyle") });
            var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, Margin = new Thickness(0, 8, 0, 0) };
            if (d.Items.Count > 0)
            {
                var all = RequestUi.Pill("Play all", () => Play(false));
                focus.Reg("play", all);
                buttons.Children.Add(all);
                var shuffle = RequestUi.Pill("Shuffle", () => Play(true), false);
                focus.Reg("shuffle", shuffle);
                buttons.Children.Add(shuffle);
            }
            var del = RequestUi.Pill("Delete playlist", OnDelete, false);
            focus.Reg("delete", del);
            buttons.Children.Add(del);
            head.Children.Add(buttons);
            body.Children.Add(head);
            if (vm.Error != null) body.Children.Add(RequestUi.Note(vm.Error));

            if (d.Items.Count == 0) body.Children.Add(RequestUi.Note("Empty. Add titles from their pages."));
            foreach (var entry in d.Items) body.Children.Add(Entry(entry));

            if (keep != null) { var idle = Dispatcher.RunIdleAsync(a => { if (!focus.Restore(keep)) focus.FocusFirst(); }); }
            else if (!focusedOnce)
            {
                focusedOnce = true;
                var idle = Dispatcher.RunIdleAsync(a => focus.FocusFirst());
            }
        }

        FrameworkElement Entry(VideoPlaylistEntry entry)
        {
            var t = entry.Title;
            var text = new StackPanel { Spacing = 4, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(new TextBlock
            {
                Text = ListsLogic.EntryName(t), Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"),
                TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis,
            });
            text.Children.Add(new TextBlock { Text = ListsLogic.EntryLine(t), Style = RequestUi.Res<Style>("MetaStyle"), TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis });

            var inner = new Grid { ColumnSpacing = 24 };
            inner.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            inner.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            inner.Children.Add(RequestUi.Thumb(t.Art?.Thumb ?? t.Art?.Backdrop ?? t.Art?.Poster, t.Title, 208, 117, 400));
            Grid.SetColumn(text, 1);
            inner.Children.Add(text);
            var hit = new Button { Style = RequestUi.Res<Style>("CardButtonStyle"), Content = inner, HorizontalAlignment = HorizontalAlignment.Stretch };
            var itemId = entry.ItemId;
            hit.Click += (s, e) => Play(false, itemId);
            focus.Reg("item:" + itemId, hit);

            var remove = RequestUi.Pill("Remove", () => _ = vm.RemoveAsync(itemId), false);
            focus.Reg("rm:" + itemId, remove);

            var row = new Grid { ColumnSpacing = 24, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.Children.Add(hit);
            Grid.SetColumn(remove, 1);
            row.Children.Add(remove);
            return row;
        }
    }
}
