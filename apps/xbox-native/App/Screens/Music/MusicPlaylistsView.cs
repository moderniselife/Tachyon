using System;
using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.MusicScreens
{
    /// <summary>
    /// The Playlists tab of a music library (PlaylistsTab in the web app): New playlist, "Import a playlist" with the imports and
    /// their progress, and the profile's playlists as tiles (press one to open it). Playlists belong to the profile, not to a
    /// library. While an import runs the list refreshes about every 5 s so songs and counts appear as they arrive.
    /// </summary>
    public sealed class MusicPlaylistsView : UserControl
    {
        readonly StackPanel body = new StackPanel { Spacing = 20, Padding = new Thickness(0, 8, 0, 120) };
        readonly RequestUi.FocusKeeper focus = new RequestUi.FocusKeeper();
        readonly DispatcherTimer poll = new DispatcherTimer { Interval = TimeSpan.FromSeconds(5) };
        VariableSizedWrapGrid tiles;
        MusicPlaylistsVm vm;
        bool focusedOnce;

        public MusicPlaylistsView()
        {
            IsTabStop = false;
            Content = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle"), Content = body };
            poll.Tick += (s, e) => { if (vm != null) _ = vm.PollAsync(); };
        }

        /// <summary>Shown: loads (every time, so a playlist made or changed elsewhere is there) and starts refreshing.</summary>
        public void Activate()
        {
            if (vm == null)
            {
                vm = new MusicPlaylistsVm(AppSession.Api);
                vm.PropertyChanged += OnVm;
                vm.Import.PropertyChanged += OnVm;
                Render();
            }
            _ = vm.StartAsync();
            poll.Start();
        }

        public void Deactivate() => poll.Stop();

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        async void OnNew()
        {
            var name = await TDialog.PromptAsync("New playlist", "What should it be called?", "Playlist name", "Create", "Cancel");
            if (string.IsNullOrWhiteSpace(name)) return;
            var id = await vm.CreateAsync(name);
            if (id != null) ShellPage.Current?.Go(RouteTable.MusicPlaylist, id);
        }

        void Render()
        {
            var keep = focus.Current();
            var keepTile = keep == null ? FocusedTile() : -1;
            focus.Clear();
            body.Children.Clear();
            tiles = null;

            var make = RequestUi.Pill("New playlist", OnNew);
            focus.Reg("new", make);
            body.Children.Add(RequestUi.Pad(make));
            if (vm.Error != null) body.Children.Add(RequestUi.Note(vm.Error));

            MusicBookUi.ImportSection(vm.Import, body, focus);

            var h = RequestUi.Heading("Your playlists");
            h.Margin = new Thickness(RequestUi.Gutter, 16, RequestUi.Gutter, 0);
            body.Children.Add(h);
            if (vm.Playlists == null)
            {
                if (vm.Error == null) body.Children.Add(new Grid { Height = 120, Children = { new Spinner() } });
            }
            else if (vm.Playlists.Count == 0) body.Children.Add(RequestUi.Note(MusicPlaylistLogic.NoPlaylists));
            else
            {
                var wrap = new VariableSizedWrapGrid { Orientation = Orientation.Horizontal, Margin = new Thickness(RequestUi.Gutter, 0, 0, 0), ItemWidth = MusicTile.Size + 24 };
                foreach (var p in vm.Playlists)
                {
                    var item = new MusicTileItem
                    {
                        Id = p.Id, Title = p.Name, Line = MusicPlaylistLogic.CountLine(p.TrackCount),
                        ImageUrl = CardItem.Media(MusicPlaylistLogic.Cover(p.Covers), 400),
                    };
                    wrap.Children.Add(new MusicTile(item, OnTile));
                }
                body.Children.Add(wrap);
                tiles = wrap;
            }

            if (keepTile >= 0)
            {
                var index = keepTile;
                var back = Dispatcher.RunIdleAsync(a => { if (tiles != null && tiles.Children.Count > 0) ((MusicTile)tiles.Children[Math.Min(index, tiles.Children.Count - 1)]).Focus(); });
            }
            else if (keep != null) { var idle = Dispatcher.RunIdleAsync(a => { if (!focus.Restore(keep)) focus.FocusFirst(); }); }
            else if (!focusedOnce && vm.Playlists != null)
            {
                focusedOnce = true;
                var idle = Dispatcher.RunIdleAsync(a => focus.Restore("new"));
            }
        }

        /// <summary>The index of the playlist tile that has focus, or -1.</summary>
        int FocusedTile()
        {
            if (tiles == null) return -1;
            var node = Windows.UI.Xaml.Input.FocusManager.GetFocusedElement() as DependencyObject;
            while (node != null)
            {
                if (node is MusicTile t) return tiles.Children.IndexOf(t);
                node = Windows.UI.Xaml.Media.VisualTreeHelper.GetParent(node);
            }
            return -1;
        }

        static void OnTile(MusicTileItem item) => ShellPage.Current?.Go(RouteTable.MusicPlaylist, item.Id);
    }
}
