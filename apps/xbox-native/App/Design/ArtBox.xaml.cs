using System;
using Tachyon.Core.Design;
using Windows.Foundation;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Media.Imaging;

namespace Tachyon.XboxNative.Design
{
    /// <summary>
    /// A picture with a coloured stand-in (ArtBox in Components.kt). Give it the full image address,
    /// the title's own colour as "#RRGGBB" and the title; the title shows in white until the picture
    /// is in. It has no rounded corners of its own: the card that holds it clips (RoundedClip).
    /// </summary>
    public sealed partial class ArtBox : UserControl
    {
        const uint Night = 0xFF07080D;

        public static readonly DependencyProperty ImageUrlProperty =
            DependencyProperty.Register(nameof(ImageUrl), typeof(string), typeof(ArtBox), new PropertyMetadata(null, (d, e) => ((ArtBox)d).LoadImage()));
        public static readonly DependencyProperty BgProperty =
            DependencyProperty.Register(nameof(Bg), typeof(string), typeof(ArtBox), new PropertyMetadata(null, (d, e) => ((ArtBox)d).PaintBackdrop()));
        public static readonly DependencyProperty TitleProperty =
            DependencyProperty.Register(nameof(Title), typeof(string), typeof(ArtBox), new PropertyMetadata("", (d, e) => ((ArtBox)d).NameText.Text = (string)e.NewValue ?? ""));
        public static readonly DependencyProperty TitleSizeProperty =
            DependencyProperty.Register(nameof(TitleSize), typeof(double), typeof(ArtBox), new PropertyMetadata(28.0, (d, e) => ((ArtBox)d).NameText.FontSize = (double)e.NewValue));
        public static readonly DependencyProperty DecodeWidthProperty =
            DependencyProperty.Register(nameof(DecodeWidth), typeof(int), typeof(ArtBox), new PropertyMetadata(400, (d, e) => ((ArtBox)d).LoadImage()));
        public static readonly DependencyProperty ShadeProperty =
            DependencyProperty.Register(nameof(Shade), typeof(bool), typeof(ArtBox), new PropertyMetadata(false, (d, e) => ((ArtBox)d).Scrim.Visibility = (bool)e.NewValue ? Visibility.Visible : Visibility.Collapsed));

        public string ImageUrl { get => (string)GetValue(ImageUrlProperty); set => SetValue(ImageUrlProperty, value); }
        /// <summary>The title's own colour, "#RRGGBB" (art.bg); anything else gives a neutral card.</summary>
        public string Bg { get => (string)GetValue(BgProperty); set => SetValue(BgProperty, value); }
        public string Title { get => (string)GetValue(TitleProperty); set => SetValue(TitleProperty, value); }
        public double TitleSize { get => (double)GetValue(TitleSizeProperty); set => SetValue(TitleSizeProperty, value); }
        /// <summary>Pixels the picture is decoded at (saves memory); 400 for posters, 640 for thumbnails.</summary>
        public int DecodeWidth { get => (int)GetValue(DecodeWidthProperty); set => SetValue(DecodeWidthProperty, value); }
        /// <summary>A dark fade over the bottom, for text on top of the art.</summary>
        public bool Shade { get => (bool)GetValue(ShadeProperty); set => SetValue(ShadeProperty, value); }

        public ArtBox()
        {
            InitializeComponent();
            NameText.FontSize = TitleSize;
            PaintBackdrop();
            SizeChanged += (s, e) => NameText.Opacity = e.NewSize.Width < 140 ? 0 : 1; // no room for words on a thumbnail
            // The picture is fetched when the box goes on screen, not as each property is set: "new ArtBox { ImageUrl = …, DecodeWidth = 1920 }"
            // used to fetch at the 400 px default before the width arrived, and a full-screen picture stayed that blurry.
            Loaded += (s, e) => { shown = true; if (wanted) LoadImage(); };
        }

        void PaintBackdrop()
        {
            var bg = Palette.ParseOr(Bg, 0xFF1B1D26);
            var brush = new LinearGradientBrush { StartPoint = new Point(0, 0), EndPoint = new Point(1, 1) };
            brush.GradientStops.Add(new GradientStop { Color = Ui.Color(Palette.Lerp(Night, bg, 0.5)), Offset = 0 });
            brush.GradientStops.Add(new GradientStop { Color = Ui.Color(Palette.Lerp(Night, bg, 0.12)), Offset = 0.5 });
            brush.GradientStops.Add(new GradientStop { Color = Ui.Color(Night), Offset = 1 });
            Backdrop.Background = brush;
        }

        bool shown, wanted;

        void LoadImage()
        {
            wanted = !shown;
            if (!shown) return;
            Picture.Opacity = 0;
            NameText.Visibility = Visibility.Visible;
            if (string.IsNullOrEmpty(ImageUrl) || !Uri.TryCreate(ImageUrl, UriKind.Absolute, out var uri))
            {
                Picture.Source = null;
                return;
            }
            Picture.Source = new BitmapImage { DecodePixelWidth = DecodeWidth, UriSource = uri };
        }

        void OnImageOpened(object sender, RoutedEventArgs e)
        {
            Picture.Opacity = 1;
            NameText.Visibility = Visibility.Collapsed;
        }

        void OnImageFailed(object sender, ExceptionRoutedEventArgs e)
        {
            Picture.Opacity = 0;
            NameText.Visibility = Visibility.Visible;
        }
    }
}
