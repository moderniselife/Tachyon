using System.Collections.Generic;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Titles;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.MusicScreens
{
    internal static class MusicUi
    {
        /// <summary>A square cover (or an artist's picture) at a fixed size, with rounded corners.</summary>
        /// <summary>"Add to playlist" for tracks: pick one of the profile's music playlists or name a new one, then say how it went.</summary>
        public static async void AddToPlaylist(IList<string> trackIds)
        {
            var vm = new AddToMusicPlaylistVm(AppSession.Api);
            var pick = await TitleDialogs.PlaylistAsync(await vm.LoadAsync());
            if (pick == null) return;
            var message = await vm.AddAsync(pick.PlaylistId, pick.NewName, trackIds);
            if (message != null) await TDialog.ConfirmAsync("Playlist", message, "OK", "Close");
        }

        public static FrameworkElement Cover(Art art, string title, double size, bool round = false)
            => Cover(CardItem.Media(art?.Poster ?? art?.Thumb, 480), art?.Bg, title, size, round);

        public static FrameworkElement Cover(string imageUrl, string bg, string title, double size, bool round = false)
        {
            var host = new Grid { Width = size, Height = size, VerticalAlignment = VerticalAlignment.Top };
            host.Children.Add(new ArtBox { ImageUrl = imageUrl, Bg = bg, Title = title ?? "", TitleSize = 24, DecodeWidth = 480 });
            RoundedClip.Apply(host, round ? size / 2 : 16);
            return host;
        }
    }
}
