using System;
using Tachyon.Core.Design;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Automation;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.Design
{
    /// <summary>
    /// A 2:3 poster card (PosterCard in Components.kt): art with rounded corners, an optional status badge and
    /// progress line, and the title and one meta line under it. Focus lifts it and draws the white ring.
    /// Handle <see cref="Click"/> to open the title.
    /// </summary>
    public sealed partial class PosterCard : UserControl
    {
        public static readonly DependencyProperty TitleProperty = Prop<string>(nameof(Title), "", c => c.Refresh());
        public static readonly DependencyProperty MetaProperty = Prop<string>(nameof(Meta), "", c => c.Refresh());
        public static readonly DependencyProperty ImageUrlProperty = Prop<string>(nameof(ImageUrl), null, c => c.Art.ImageUrl = c.ImageUrl);
        public static readonly DependencyProperty BgProperty = Prop<string>(nameof(Bg), null, c => c.Art.Bg = c.Bg);
        public static readonly DependencyProperty ProgressProperty = Prop<double>(nameof(Progress), 0.0, c => c.Refresh());
        public static readonly DependencyProperty PillProperty = Prop<string>(nameof(Pill), null, c => c.Refresh());
        public static readonly DependencyProperty InteractiveProperty = Prop<bool>(nameof(Interactive), false, c => c.Refresh());
        public static readonly DependencyProperty SquareProperty = Prop<bool>(nameof(Square), false, c => c.Refresh());
        public static readonly DependencyProperty BusyProperty = Prop<bool>(nameof(Busy), false, c => c.Refresh());
        public static readonly DependencyProperty ChipLabelProperty = Prop<string>(nameof(ChipLabel), null, c => c.Refresh());
        public static readonly DependencyProperty BadgeProperty = Prop<string>(nameof(Badge), null, c => c.Refresh());

        static DependencyProperty Prop<T>(string name, T def, Action<PosterCard> changed) =>
            DependencyProperty.Register(name, typeof(T), typeof(PosterCard), new PropertyMetadata(def, (d, e) => changed((PosterCard)d)));

        public string Title { get => (string)GetValue(TitleProperty); set => SetValue(TitleProperty, value); }
        public string Meta { get => (string)GetValue(MetaProperty); set => SetValue(MetaProperty, value); }
        /// <summary>The full image address (the caller builds it from the server address, art path and token).</summary>
        public string ImageUrl { get => (string)GetValue(ImageUrlProperty); set => SetValue(ImageUrlProperty, value); }
        /// <summary>The title's own colour, "#RRGGBB".</summary>
        public string Bg { get => (string)GetValue(BgProperty); set => SetValue(BgProperty, value); }
        /// <summary>How much has been watched, 0 to 1; 0 hides the line.</summary>
        public double Progress { get => (double)GetValue(ProgressProperty); set => SetValue(ProgressProperty, value); }
        /// <summary>A badge id ("new-episode", "binge-ready", ...); anything else shows none.</summary>
        public string Badge { get => (string)GetValue(BadgeProperty); set => SetValue(BadgeProperty, value); }

        /// <summary>Search: the label at the bottom-left ("play", "request" or "requested"); null shows none.</summary>
        public string Pill { get => (string)GetValue(PillProperty); set => SetValue(PillProperty, value); }

        /// <summary>Search: Play and Request are a button of their own (<see cref="ChipClick"/>), separate from the poster's <see cref="Click"/>.</summary>
        public bool Interactive { get => (bool)GetValue(InteractiveProperty); set => SetValue(InteractiveProperty, value); }
        /// <summary>A square cover (an album, an artist) instead of a 2:3 poster.</summary>
        public bool Square { get => (bool)GetValue(SquareProperty); set => SetValue(SquareProperty, value); }
        /// <summary>The chip's request is on its way: it says "Requesting…".</summary>
        public bool Busy { get => (bool)GetValue(BusyProperty); set => SetValue(BusyProperty, value); }
        /// <summary>What the controller's narrator says for the chip ("Play Ted", "Request Ted").</summary>
        public string ChipLabel { get => (string)GetValue(ChipLabelProperty); set => SetValue(ChipLabelProperty, value); }

        UIElement pillView;
        Button chipButton;

        /// <summary>The chip was pressed (the poster itself was not).</summary>
        public event RoutedEventHandler ChipClick;

        public event RoutedEventHandler Click;

        public PosterCard()
        {
            InitializeComponent();
            RoundedClip.Apply(Face, 14);
            Hit.ContextRequested += (s, e) => { if (chipButton == null || Busy) return; e.Handled = true; ChipClick?.Invoke(this, new RoutedEventArgs()); };
            Refresh();
        }

        /// <summary>Puts focus on the card (for the first card of a screen).</summary>
        public bool Focus() => Hit.Focus(FocusState.Programmatic);

        /// <summary>Puts focus on the chip (when there is one), else on the poster.</summary>
        public bool FocusChip() => chipButton != null ? chipButton.Focus(FocusState.Programmatic) : Hit.Focus(FocusState.Programmatic);

        void OnHit(object sender, RoutedEventArgs e) => Click?.Invoke(this, e);

        void OnChip(object sender, RoutedEventArgs e) => ChipClick?.Invoke(this, e);

        void Refresh()
        {
            if (TitleText == null) return;
            Art.Title = Title ?? "";
            TitleText.Text = Title ?? "";
            MetaText.Text = Meta ?? "";
            MetaText.Visibility = string.IsNullOrWhiteSpace(Meta) ? Visibility.Collapsed : Visibility.Visible;
            Bar.Value = Progress;
            Bar.Visibility = Progress > 0 ? Visibility.Visible : Visibility.Collapsed;
            var colour = Palette.Badge(Badge);
            var label = Palette.BadgeLabel(Badge);
            if (colour.HasValue && label != null)
            {
                BadgeText.Text = label;
                BadgeHost.Background = Ui.Brush((colour.Value & 0x00FFFFFFu) | 0x4D000000u); // 30 % of the status colour
                BadgeHost.Visibility = Visibility.Visible;
            }
            else BadgeHost.Visibility = Visibility.Collapsed;
            Hit.Height = Square ? 224 : 336;
            if (pillView != null) { Face.Children.Remove(pillView); pillView = null; }
            if (chipButton != null) { chipButton.Click -= OnChip; chipButton = null; ChipHost.Child = null; }
            ChipHost.Visibility = Visibility.Collapsed;
            if (!string.IsNullOrEmpty(Pill))
            {
                if (Interactive && (Pill == "play" || Pill == "request"))
                {
                    // for a mouse. The D-pad goes from poster to poster (the title's page has the same button); Menu on the poster presses it.
                    chipButton = new Button { Style = Application.Current.Resources["CardButtonStyle"] as Style, Content = SearchPill.Make(Pill, true, Busy), IsEnabled = !Busy, IsTabStop = false };
                    chipButton.Click += OnChip;
                    AutomationProperties.SetName(chipButton, string.IsNullOrEmpty(ChipLabel) ? (Pill == "play" ? "Play " : "Request ") + Title : ChipLabel);
                    ChipHost.Child = chipButton;
                    ChipHost.Visibility = Visibility.Visible;
                }
                else Face.Children.Add(pillView = SearchPill.Make(Pill));
            }
            var name = string.IsNullOrWhiteSpace(Meta) ? Title : Title + ", " + Meta;
            AutomationProperties.SetName(Hit, string.IsNullOrEmpty(Pill) ? name : name + ", " + SearchPill.Spoken(Pill));
        }
    }
}
