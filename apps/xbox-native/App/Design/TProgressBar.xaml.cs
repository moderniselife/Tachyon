using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.Design
{
    /// <summary>The 4 px accent progress line on a track, 0 to 1 (ProgressBar in Components.kt).</summary>
    public sealed partial class TProgressBar : UserControl
    {
        public static readonly DependencyProperty ValueProperty =
            DependencyProperty.Register(nameof(Value), typeof(double), typeof(TProgressBar), new PropertyMetadata(0.0, (d, e) => ((TProgressBar)d).Update()));

        public double Value { get => (double)GetValue(ValueProperty); set => SetValue(ValueProperty, value); }

        public TProgressBar()
        {
            InitializeComponent();
            Update();
        }

        void Update()
        {
            var v = double.IsNaN(Value) ? 0 : System.Math.Max(0, System.Math.Min(1, Value));
            Done.Width = new GridLength(v, GridUnitType.Star);
            Left.Width = new GridLength(1 - v, GridUnitType.Star);
        }
    }
}
