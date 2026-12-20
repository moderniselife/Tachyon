using Tachyon.Core.Design;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.Design
{
    /// <summary>A round profile picture: the first letter of the name on a blue gradient, or a flat colour (Avatar in Components.kt).</summary>
    public sealed partial class Avatar : UserControl
    {
        public static readonly DependencyProperty ProfileProperty =
            DependencyProperty.Register(nameof(Profile), typeof(string), typeof(Avatar), new PropertyMetadata("?", (d, e) => ((Avatar)d).Update()));
        public static readonly DependencyProperty DiameterProperty =
            DependencyProperty.Register(nameof(Diameter), typeof(double), typeof(Avatar), new PropertyMetadata(64.0, (d, e) => ((Avatar)d).Update()));
        public static readonly DependencyProperty ColorHexProperty =
            DependencyProperty.Register(nameof(ColorHex), typeof(string), typeof(Avatar), new PropertyMetadata(null, (d, e) => ((Avatar)d).Update()));

        public static readonly DependencyProperty IconProperty =
            DependencyProperty.Register(nameof(Icon), typeof(string), typeof(Avatar), new PropertyMetadata(null, (d, e) => ((Avatar)d).Update()));

        /// <summary>An emoji shown instead of the first letter.</summary>
        public string Icon { get => (string)GetValue(IconProperty); set => SetValue(IconProperty, value); }

        /// <summary>The profile's name; only its first letter is shown.</summary>
        public string Profile { get => (string)GetValue(ProfileProperty); set => SetValue(ProfileProperty, value); }
        public double Diameter { get => (double)GetValue(DiameterProperty); set => SetValue(DiameterProperty, value); }
        /// <summary>A flat colour "#RRGGBB" instead of the gradient.</summary>
        public string ColorHex { get => (string)GetValue(ColorHexProperty); set => SetValue(ColorHexProperty, value); }

        public Avatar()
        {
            InitializeComponent();
            Update();
        }

        void Update()
        {
            if (Disc == null) return;
            Disc.Width = Disc.Height = Diameter;
            Disc.CornerRadius = new CornerRadius(Diameter / 2);
            Letter.FontSize = Diameter * 0.4;
            Letter.Text = Tachyon.Core.ProfileLook.Mark(Profile, Icon);
            if (Palette.TryParse(ColorHex, out var flat))
            {
                From.Color = To.Color = Ui.Color(flat);
            }
            else
            {
                From.Color = Ui.Color(0xFF8FA2FF);
                To.Color = Ui.Color(0xFF4E62D8);
            }
        }
    }
}
