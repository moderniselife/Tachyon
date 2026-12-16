using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.Shell
{
    /// <summary>The empty shell's start page, so a console install is recognisable. Debug builds add a way into the design gallery.</summary>
    public sealed partial class MainPage : Page
    {
        public MainPage()
        {
            InitializeComponent();
#if DEBUG
            GalleryButton.Visibility = Visibility.Visible;
            Loaded += (s, e) => GalleryButton.Focus(FocusState.Programmatic);
#endif
        }

        void OnGallery(object sender, RoutedEventArgs e) => ShellPage.Current?.Go(RouteTable.Gallery);
    }
}
