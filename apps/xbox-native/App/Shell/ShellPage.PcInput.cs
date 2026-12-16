using Tachyon.Core.Design;
using Tachyon.XboxNative.Design;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.Shell
{
    /// <summary>The shell's extras for a mouse and keyboard on a PC (nothing here exists on a console).</summary>
    public sealed partial class ShellPage
    {
        Button pcBack;

        /// <summary>A round Back button in the top left, for people with a mouse. Hidden on a console and on pages that have their own.</summary>
        void InstallPcInput()
        {
            if (PcInput.IsXbox) return;
            pcBack = new Button
            {
                Style = (Style)Application.Current.Resources["IconButtonStyle"],
                HorizontalAlignment = HorizontalAlignment.Left,
                VerticalAlignment = VerticalAlignment.Top,
                Margin = new Thickness(24, 40, 0, 0),
                Width = 56, Height = 56, Padding = new Thickness(0),
                IsTabStop = false, // the mouse's: the keys and the D-pad keep their own way back
                Visibility = Visibility.Collapsed,
            };
            pcBack.Content = new TIcon { Glyph = "Chevron", Size = 28, RenderTransformOrigin = new Windows.Foundation.Point(0.5, 0.5), RenderTransform = new ScaleTransform { ScaleX = -1 } };
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(pcBack, "Back");
            Windows.UI.Xaml.Controls.ToolTipService.SetToolTip(pcBack, "Back");
            pcBack.Click += (s, e) => TryBack();
            ((Grid)Content).Children.Add(pcBack);
        }

        void UpdatePcBack()
        {
            if (pcBack == null) return;
            pcBack.Visibility = PcInputLogic.ShowBackButton(PcInput.IsXbox, current?.Route) ? Visibility.Visible : Visibility.Collapsed;
        }

        /// <summary>F11 or F: full screen from anywhere on a PC (the player has its own F). True when it was used.</summary>
        bool PcFullScreenKey(Windows.System.VirtualKey key)
        {
            if (PcInput.IsXbox || current?.Route == RouteTable.Player) return false;
            if (key != Windows.System.VirtualKey.F11 && !(key == Windows.System.VirtualKey.F && !PcInput.IsTextEntryFocused())) return false;
            PcInput.ToggleFullScreen();
            return true;
        }

        /// <summary>Backspace goes back too (not in a text box, and not where a page uses it itself).</summary>
        bool PcBackspaceBack(Windows.System.VirtualKey key) =>
            key == Windows.System.VirtualKey.Back && !PcInput.IsTextEntryFocused() && PcInputLogic.BackKeysApply(current?.Route);

        /// <summary>The mouse's right button goes back (not in a text box, where it opens the copy and paste menu).</summary>
        bool PcRightClickBack(Windows.UI.Core.PointerEventArgs e) =>
            !PcInput.IsXbox && PcInput.IsMouse(e) && e.CurrentPoint.Properties.IsRightButtonPressed
            && !PcInput.IsTextEntryFocused() && PcInputLogic.BackKeysApply(current?.Route);
    }
}
