using System.Collections.Generic;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Controls.Primitives;

namespace Tachyon.XboxNative.LibraryScreens
{
    /// <summary>What a poster or landscape card in a grid or row shows, ready to bind (the server's addresses already resolved).</summary>
    public sealed class CardItem
    {
        public TitleCard Card { get; set; }
        public string Id => Card.Id;
        public string Title => Card.Title ?? "";
        public string Meta => Card.Meta ?? "";
        public string Bg => Card.Art?.Bg;
        public double Progress => Card.Progress ?? 0.0;
        public string Badge => Card.Badge;
        /// <summary>Why it is suggested ("Because you liked Severance"), on Discover.</summary>
        public string Reason => Card.Reason;
        public string ImageUrl { get; set; }

        public static CardItem Poster(TitleCard c) =>
            new CardItem { Card = c, ImageUrl = Media(c.Art?.Poster, 400) };

        /// <summary>A landscape card prefers the wide picture and falls back to the poster.</summary>
        public static CardItem Landscape(TitleCard c) =>
            new CardItem { Card = c, ImageUrl = Media(c.Art?.Thumb ?? c.Art?.Backdrop ?? c.Art?.Poster, 640) };

        /// <summary>A server address of a picture with the sign-in token and a size added (null when there is no picture).</summary>
        public static string Media(string path, int width)
        {
            var s = AppSession.Store.Current;
            return Urls.Media(s.ServerUrl, path, s.Token, width);
        }
    }

    /// <summary>Small things the library, search and taste screens share.</summary>
    internal static class Chips
    {
        /// <summary>A chip (the pill that stays lit when chosen). The key is kept in Tag.</summary>
        public static ToggleButton Make(string key, string label, bool on, RoutedEventHandler click)
        {
            var b = new ToggleButton
            {
                Style = (Style)Application.Current.Resources["ChipStyle"],
                Content = label,
                Tag = key,
                IsChecked = on,
            };
            b.Click += click;
            return b;
        }

        /// <summary>Lights the chip whose key is chosen and unlights the rest.</summary>
        public static void Select(Panel row, string key)
        {
            foreach (var b in row.Children.OfType<ToggleButton>()) b.IsChecked = (string)b.Tag == key;
        }

        /// <summary>A row of chips that scrolls sideways when there are more than fit.</summary>
        public static ScrollViewer Scroller(StackPanel row)
        {
            row.Orientation = Orientation.Horizontal;
            row.Spacing = 16;
            return new ScrollViewer
            {
                Style = (Style)Application.Current.Resources["RowScrollerStyle"],
                Content = row,
            };
        }

        public static void OpenTitle(string id)
        {
            if (!string.IsNullOrEmpty(id)) ShellPage.Current.Go(RouteTable.Title, id);
        }
    }
}
