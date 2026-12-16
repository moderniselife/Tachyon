using System;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.RequestScreens;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Automation;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.MusicScreens
{
    /// <summary>What an album or artist tile shows (AlbumTile in Android's MusicScreens.kt, and the round artist tile of MusicScreen).</summary>
    public sealed class MusicTileItem
    {
        public string Id { get; set; }
        public string Title { get; set; } = "";
        public string Line { get; set; } = "";
        public string ImageUrl { get; set; }
        public string Bg { get; set; }
        /// <summary>An artist: the picture is a circle.</summary>
        public bool Round { get; set; }

        public static MusicTileItem Album(AlbumCard a) => new MusicTileItem
        {
            Id = a.Id, Title = a.Title ?? "", Line = MusicLogic.AlbumLine(a), ImageUrl = CardItem.Media(a.Art?.Poster ?? a.Art?.Thumb, 400), Bg = a.Art?.Bg,
        };

        public static MusicTileItem Artist(ArtistCard a) => new MusicTileItem
        {
            Id = a.Id, Title = a.Name ?? "", Line = MusicLogic.ArtistLine(a), ImageUrl = CardItem.Media(a.Art?.Poster ?? a.Art?.Thumb, 400), Bg = a.Art?.Bg, Round = true,
        };
    }

    /// <summary>
    /// A square album cover or round artist picture with its name and a line under it. It is the page's focus target and handles
    /// <see cref="Chosen"/>. Derives from UserControl (Button and Border are sealed in UWP); the grid hands it an item with <see cref="Set"/>.
    /// </summary>
    public sealed class MusicTile : UserControl
    {
        public const double Size = 224;

        readonly Button hit;
        readonly Grid face = new Grid { Width = Size, Height = Size };
        readonly ArtBox art = new ArtBox { DecodeWidth = 400, TitleSize = 24 };
        readonly TextBlock name;
        readonly TextBlock line;

        /// <summary>Raised with the item when the tile is pressed.</summary>
        public event Action<MusicTileItem> Chosen;
        MusicTileItem item;
        bool clipped;

        public MusicTile()
        {
            IsTabStop = false;
            Width = Size;
            Margin = new Thickness(0, 0, 24, 28);
            face.Children.Add(art);
            hit = new Button { Style = RequestUi.Res<Style>("CardButtonStyle"), Width = Size, Height = Size, Content = face, Padding = new Thickness(0) };
            hit.Click += (s, e) => { if (item != null) Chosen?.Invoke(item); };
            name = new TextBlock
            {
                Style = RequestUi.Res<Style>("BodyStyle"), LineHeight = 30, TextWrapping = TextWrapping.NoWrap,
                TextTrimming = TextTrimming.CharacterEllipsis, Foreground = RequestUi.Res<Windows.UI.Xaml.Media.Brush>("InkBrush"),
            };
            line = new TextBlock { Style = RequestUi.Res<Style>("MetaStyle"), TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis };
            var stack = new StackPanel { Spacing = 10 };
            stack.Children.Add(hit);
            stack.Children.Add(name);
            stack.Children.Add(line);
            Content = stack;
        }

        public MusicTile(MusicTileItem it, Action<MusicTileItem> chosen) : this()
        {
            Chosen += chosen;
            Set(it);
        }

        public void Set(MusicTileItem it)
        {
            item = it;
            if (it == null) return;
            art.Title = it.Title;
            art.Bg = it.Bg;
            art.ImageUrl = it.ImageUrl;
            name.Text = it.Title;
            line.Text = it.Line ?? "";
            line.Visibility = string.IsNullOrWhiteSpace(it.Line) ? Visibility.Collapsed : Visibility.Visible;
            if (!clipped) { clipped = true; RoundedClip.Apply(face, it.Round ? Size / 2 : 14); }   // a tile's kind never changes (albums and artists have their own grids)
            AutomationProperties.SetName(hit, it.Title + (string.IsNullOrWhiteSpace(it.Line) ? "" : ", " + it.Line));
        }

        public bool Focus() => hit.Focus(FocusState.Programmatic);
    }
}
