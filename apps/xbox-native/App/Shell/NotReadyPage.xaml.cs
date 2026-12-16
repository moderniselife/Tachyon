using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.Shell
{
    public sealed partial class NotReadyPage : Page
    {
        public NotReadyPage()
        {
            InitializeComponent();
            Loaded += (s, e) => BackButton.Focus(FocusState.Programmatic);
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            Detail.Text = "The native app is still being built (" + e.Parameter + ").";
        }

        void OnBack(object sender, RoutedEventArgs e)
        {
            if (Frame.CanGoBack) Frame.GoBack();
        }
    }
}
