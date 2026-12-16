using System.Collections.Generic;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.RequestScreens;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Automation;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.ListScreens
{
    /// <summary>
    /// A collection or playlist: up to four posters in a square, its name and a line under it (ListCard and Mosaic in
    /// Android's Screens2.kt). Derives from UserControl (Button and Border are sealed in UWP).
    /// </summary>
    public sealed class MosaicCard : UserControl
    {
        const double Size = 256;
        readonly Button hit;

        public event RoutedEventHandler Click;

        public MosaicCard(string name, string line, IList<Art> art)
        {
            IsTabStop = false;
            Width = Size;
            var face = new Grid { Width = Size, Height = Size, RowSpacing = 2, ColumnSpacing = 2, Background = RequestUi.Res<Brush>("SurfaceBrush") };
            face.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
            face.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
            face.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            face.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var count = art == null ? 0 : System.Math.Min(4, art.Count);
            if (count == 0)
            {
                // no pictures yet: the first letter of the name
                var letter = new TextBlock
                {
                    Text = string.IsNullOrEmpty(name) ? "" : name.Substring(0, 1).ToUpperInvariant(), FontSize = 96, FontWeight = Windows.UI.Text.FontWeights.Bold,
                    Foreground = RequestUi.Res<Brush>("Ink2Brush"), HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center,
                };
                Grid.SetRowSpan(letter, 2);
                Grid.SetColumnSpan(letter, 2);
                face.Children.Add(letter);
            }
            else
            {
                for (var i = 0; i < count; i++)
                {
                    var cell = new ArtBox { ImageUrl = CardItem.Media(art[i].Poster ?? art[i].Thumb, 200), Bg = art[i].Bg, Title = "", DecodeWidth = 200 };
                    Grid.SetRow(cell, i / 2);
                    Grid.SetColumn(cell, i % 2);
                    face.Children.Add(cell);
                }
            }
            RoundedClip.Apply(face, 16);

            hit = new Button { Style = RequestUi.Res<Style>("CardButtonStyle"), Width = Size, Height = Size, Content = face, Padding = new Thickness(0) };
            hit.Click += (s, e) => Click?.Invoke(this, e);
            AutomationProperties.SetName(hit, name + ", " + line);

            var stack = new StackPanel { Spacing = 10 };
            stack.Children.Add(hit);
            stack.Children.Add(new TextBlock
            {
                Text = name, Style = RequestUi.Res<Style>("BodyStyle"), LineHeight = 30, TextWrapping = TextWrapping.NoWrap,
                TextTrimming = TextTrimming.CharacterEllipsis, Foreground = RequestUi.Res<Brush>("InkBrush"),
            });
            stack.Children.Add(new TextBlock { Text = line, Style = RequestUi.Res<Style>("MetaStyle"), TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis });
            Content = stack;
        }

        public bool Focus() => hit.Focus(FocusState.Programmatic);
    }

    /// <summary>A title put on My List before the library had it: its poster marked "Not here yet".</summary>
    public sealed class WaitingCard : UserControl
    {
        readonly Button hit;

        public event RoutedEventHandler Click;

        public WaitingCard(string title, int? year, string imageUrl)
        {
            IsTabStop = false;
            Width = 224;
            var face = new Grid();
            face.Children.Add(new ArtBox { ImageUrl = imageUrl, Title = title, TitleSize = 28, DecodeWidth = 400 });
            face.Children.Add(new Border
            {
                HorizontalAlignment = HorizontalAlignment.Left,
                VerticalAlignment = VerticalAlignment.Bottom,
                Margin = new Thickness(16),
                CornerRadius = new CornerRadius(20),
                Padding = new Thickness(18, 6, 18, 6),
                Background = RequestUi.Res<Brush>("FrostBrush"),
                Child = new TextBlock { Text = "Not here yet", FontSize = 20, FontWeight = Windows.UI.Text.FontWeights.SemiBold, Foreground = RequestUi.Res<Brush>("InkBrush") },
            });
            RoundedClip.Apply(face, 14);
            hit = new Button { Style = RequestUi.Res<Style>("CardButtonStyle"), Width = 224, Height = 336, Content = face };
            hit.Click += (s, e) => Click?.Invoke(this, e);
            AutomationProperties.SetName(hit, title + ", not here yet");
            var stack = new StackPanel { Spacing = 12 };
            stack.Children.Add(hit);
            stack.Children.Add(new TextBlock
            {
                Text = title, Style = RequestUi.Res<Style>("BodyStyle"), LineHeight = 30, TextWrapping = TextWrapping.NoWrap,
                TextTrimming = TextTrimming.CharacterEllipsis, Foreground = RequestUi.Res<Brush>("InkBrush"),
            });
            Content = stack;
        }
    }
}
