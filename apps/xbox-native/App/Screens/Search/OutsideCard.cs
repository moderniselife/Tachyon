using System;
using Tachyon.XboxNative.Design;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Automation;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.SearchScreens
{
    /// <summary>
    /// A film or show the library doesn't have (a search match, or one Discover suggests): its poster marked
    /// Request, or Requested when someone has already asked (OutsideCard in Android's LibraryScreens.kt).
    /// </summary>
    public sealed class OutsideCard : UserControl
    {
        readonly Button hit;

        public event RoutedEventHandler Click;

        public OutsideCard(string title, int? year, string imageUrl, bool asked)
        {
            IsTabStop = false;
            Width = 224;
            var face = new Grid();
            face.Children.Add(new ArtBox { ImageUrl = imageUrl, Title = title, TitleSize = 28, DecodeWidth = 400 });
            var badge = new Border
            {
                HorizontalAlignment = HorizontalAlignment.Left,
                VerticalAlignment = VerticalAlignment.Bottom,
                Margin = new Thickness(16),
                CornerRadius = new CornerRadius(20),
                Padding = new Thickness(18, 6, 18, 6),
                Background = (Windows.UI.Xaml.Media.Brush)Application.Current.Resources["FrostBrush"],
                Child = new TextBlock
                {
                    Text = asked ? "Requested" : "Request",
                    FontSize = 20,
                    FontWeight = Windows.UI.Text.FontWeights.SemiBold,
                    Foreground = (Windows.UI.Xaml.Media.Brush)Application.Current.Resources["InkBrush"],
                },
            };
            face.Children.Add(badge);
            RoundedClip.Apply(face, 14);

            hit = new Button
            {
                Style = (Style)Application.Current.Resources["CardButtonStyle"],
                Width = 224,
                Height = 336,
                Content = face,
            };
            hit.Click += (s, e) => Click?.Invoke(this, e);
            AutomationProperties.SetName(hit, title + (year == null ? "" : ", " + year) + ", not in the library");

            var text = new StackPanel { Spacing = 2 };
            text.Children.Add(new TextBlock
            {
                Text = title,
                Style = (Style)Application.Current.Resources["BodyStyle"],
                LineHeight = 30,
                TextWrapping = TextWrapping.NoWrap,
                TextTrimming = TextTrimming.CharacterEllipsis,
                Foreground = (Windows.UI.Xaml.Media.Brush)Application.Current.Resources["InkBrush"],
            });
            if (year != null)
                text.Children.Add(new TextBlock { Text = year.Value.ToString(), Style = (Style)Application.Current.Resources["MetaStyle"] });

            var stack = new StackPanel { Spacing = 12 };
            stack.Children.Add(hit);
            stack.Children.Add(text);
            Content = stack;
        }

        public bool Focus() => hit.Focus(FocusState.Programmatic);
    }
}
