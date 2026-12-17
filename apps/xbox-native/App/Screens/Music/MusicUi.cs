using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LibraryScreens;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.MusicScreens
{
    internal static class MusicUi
    {
        /// <summary>A square cover (or an artist's picture) at a fixed size, with rounded corners.</summary>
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
