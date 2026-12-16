using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Media.Imaging;

namespace Tachyon.XboxNative.LiveScreens
{
    /// <summary>A channel's logo on a dark tile; the channel number stands in until it loads or when there is none.</summary>
    public sealed class ChannelLogo : Grid
    {
        public static readonly DependencyProperty LogoUrlProperty =
            DependencyProperty.Register(nameof(LogoUrl), typeof(string), typeof(ChannelLogo), new PropertyMetadata(null, (d, e) => ((ChannelLogo)d).ShowLogo()));
        public static readonly DependencyProperty NumberProperty =
            DependencyProperty.Register(nameof(Number), typeof(string), typeof(ChannelLogo), new PropertyMetadata("", (d, e) => ((ChannelLogo)d).fallback.Text = (string)e.NewValue ?? ""));

        public string LogoUrl { get { return (string)GetValue(LogoUrlProperty); } set { SetValue(LogoUrlProperty, value); } }
        public string Number { get { return (string)GetValue(NumberProperty); } set { SetValue(NumberProperty, value); } }

        readonly TextBlock fallback = new TextBlock
        {
            FontSize = 28,
            FontWeight = Windows.UI.Text.FontWeights.Bold,
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center,
            Foreground = (Brush)Application.Current.Resources["Ink3Brush"],
        };
        readonly Image picture = new Image { Stretch = Stretch.Uniform, Margin = new Thickness(10), Visibility = Visibility.Collapsed };

        public ChannelLogo()
        {
            Background = (Brush)Application.Current.Resources["FillBrush"];
            CornerRadius = new CornerRadius(14);
            Children.Add(fallback);
            Children.Add(picture);
            picture.ImageOpened += (s, e) => { picture.Visibility = Visibility.Visible; fallback.Visibility = Visibility.Collapsed; };
            picture.ImageFailed += (s, e) => { picture.Visibility = Visibility.Collapsed; fallback.Visibility = Visibility.Visible; };
        }

        void ShowLogo()
        {
            picture.Visibility = Visibility.Collapsed;
            fallback.Visibility = Visibility.Visible;
            var url = LogoUrl;
            System.Uri uri;
            if (string.IsNullOrEmpty(url) || !System.Uri.TryCreate(url, System.UriKind.Absolute, out uri)) { picture.Source = null; return; }
            picture.Source = new BitmapImage { UriSource = uri, DecodePixelWidth = 160 };
        }
    }
}
