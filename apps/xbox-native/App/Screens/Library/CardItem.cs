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
        /// <summary>Search: the label on the poster ("play", "request", "requested"); null elsewhere.</summary>
        public string Pill { get; set; }
        /// <summary>Search: set on a match the library doesn't have (open its request page, not a title).</summary>
        public OutsideHit Outside { get; set; }

        /// <summary>Search: what this card stands for (a title, artist, album or book, in the library or not).</summary>
        public SearchEntry Entry { get; set; }
        /// <summary>Search: an album or artist cover is square.</summary>
        public bool Square { get; set; }
        /// <summary>Search: what is said for the chip ("Play Ted", "Request Ted").</summary>
        public string ChipLabel { get; set; }

        /// <summary>A search result, library or not, with its Play / Request / Requested label (<paramref name="pill"/> null: none, a profile that can't request).</summary>
        public static CardItem Search(SearchEntry e, string pill)
        {
            var card = e.Library ?? new TitleCard { Id = "", Title = e.Title, Year = e.Outside?.Year, Meta = e.Subtitle };
            var s = AppSession.Store.Current;
            var image = e.InLibrary ? Media(e.Cover, 400) : ExternalArt.Url(s.ServerUrl, e.Cover, s.Token, 400);
            return new CardItem { Card = card, ImageUrl = image, Pill = pill, Outside = e.Outside, Entry = e, Square = e.Square, ChipLabel = SearchChips.Label(e) };
        }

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

        /// <summary>
        /// A row of chips that scrolls sideways when there are more than fit. It runs to the screen's edges with the first chip on the
        /// gutter, and has room above and below, so a chip's focus outline is never cut. In a place that already has the gutter, give
        /// <paramref name="outset"/> so the row reaches past it.
        /// </summary>
        public static ScrollViewer Scroller(StackPanel row, double pad = 96, double outset = 0)
        {
            row.Orientation = Orientation.Horizontal;
            row.Spacing = 16;
            row.Padding = new Thickness(pad, 12, pad, 12);
            return new ScrollViewer
            {
                Style = (Style)Application.Current.Resources["RowScrollerStyle"],
                Content = row,
                Margin = new Thickness(-outset, -12, -outset, -12),
            };
        }

        public static void OpenTitle(string id)
        {
            if (!string.IsNullOrEmpty(id)) ShellPage.Current.Go(RouteTable.Title, id);
        }
    }
}
