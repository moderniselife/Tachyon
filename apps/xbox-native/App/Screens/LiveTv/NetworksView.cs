using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Automation;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.LiveScreens
{
    /// <summary>
    /// Live TV's front page, as on the web (NetworksView): an "on now" billboard with Watch live, Record and More on the network; the networks as
    /// logo tiles; then a row of each network's channels with what they show now, ending in a "See all" card. Nothing here loads every channel:
    /// one call brings the networks with a dozen channels each. A on a card watches the channel; a tile or "See all" opens the network.
    /// </summary>
    public sealed class NetworksView : UserControl
    {
        readonly StackPanel body = new StackPanel { Spacing = 20, Padding = new Thickness(0, 8, 0, 120) };
        readonly StackPanel content = new StackPanel { Spacing = 20 };
        readonly Grid busy = new Grid { Height = 160, Children = { new Spinner() } };
        readonly ErrorView problem = new ErrorView { Height = 220, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0), Visibility = Visibility.Collapsed };
        readonly TextBlock empty = new TextBlock
        {
            Text = "No channels yet. Add a tuner on your server.", Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("Ink2Brush"),
            Margin = new Thickness(RequestUi.Gutter, 24, RequestUi.Gutter, 0), Visibility = Visibility.Collapsed,
        };
        readonly TextBlock notice = new TextBlock
        {
            Style = RequestUi.Res<Style>("MetaStyle"), Foreground = RequestUi.Res<Brush>("AccentBrush"),
            Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0), Visibility = Visibility.Collapsed,
        };
        readonly RequestUi.FocusKeeper focus = new RequestUi.FocusKeeper();
        readonly List<LiveBar> bars = new List<LiveBar>();
        readonly DispatcherTimer refresh = new DispatcherTimer { Interval = TimeSpan.FromSeconds(60) };
        LiveNetworksVm vm;
        string builtFor;
        bool focusedOnce;

        public NetworksView()
        {
            IsTabStop = false;
            HorizontalContentAlignment = HorizontalAlignment.Stretch;
            VerticalContentAlignment = VerticalAlignment.Stretch;
            body.Children.Add(notice);
            body.Children.Add(busy);
            body.Children.Add(problem);
            body.Children.Add(empty);
            body.Children.Add(content);
            Content = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle"), Content = body };
            problem.Retry += (s, e) => { var _ = vm.StartAsync(); };
            refresh.Tick += (s, e) => Tick();
        }

        /// <summary>The line under "Live TV" while this tab is open ("15 networks · 10,174 channels · ...").</summary>
        public string Summary => vm == null || vm.Networks.Count == 0 ? "" : vm.Subtitle;
        public event EventHandler SummaryChanged;

        /// <summary>Starts loading (once). Later calls just bring what is on now up to date.</summary>
        public void Start(ApiClient api)
        {
            if (vm != null) { var _ = vm.RefreshAsync(); return; }
            vm = new LiveNetworksVm(api);
            vm.PropertyChanged += OnVm;
            Render();
            var start = vm.StartAsync();
        }

        /// <summary>The minute timer runs only while the page is open.</summary>
        public void Resume() => refresh.Start();
        public void Pause() => refresh.Stop();

        public bool FocusFirst() => focus.FocusFirst();

        void Tick()
        {
            var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
            foreach (var b in bars) b.Update(now);
            var _ = vm?.RefreshAsync();
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        void Render()
        {
            if (vm == null) return;
            busy.Visibility = vm.Loading && vm.Networks.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
            if (vm.Error != null && vm.Networks.Count == 0) { problem.Message = vm.Error; problem.Visibility = Visibility.Visible; }
            else problem.Visibility = Visibility.Collapsed;
            empty.Visibility = vm.IsEmpty ? Visibility.Visible : Visibility.Collapsed;
            notice.Text = vm.Notice ?? "";
            notice.Visibility = vm.Notice == null ? Visibility.Collapsed : Visibility.Visible;

            // Rebuild only when what is shown changed, so the D-pad stays where it is at each minute's refresh.
            var signature = Signature();
            if (signature == builtFor) return;
            builtFor = signature;
            var keep = focus.Current();
            Build();
            if (keep != null && !focus.Restore(keep) && !focus.Restore("watch")) keep = null;
            if (keep == null && !focusedOnce && vm.Networks.Count > 0)
            {
                focusedOnce = true;
                var idle = Dispatcher.RunIdleAsync(a => FocusFirst());
            }
            SummaryChanged?.Invoke(this, EventArgs.Empty);
        }

        string Signature()
        {
            var f = vm.Featured;
            var parts = new List<string>
            {
                f == null ? "-" : f.Channel.Id + "/" + f.Programme.Id + "/" + vm.IsRecorded(f.Programme),
                vm.CanRecord.ToString(),
            };
            foreach (var n in vm.Networks)
            {
                parts.Add(n.Id + ":" + n.Name + ":" + n.ChannelCount + ":" + n.OnNowCount + ":" + n.Colour + ":" + n.Logo);
                foreach (var c in n.Preview ?? new List<Channel>())
                    parts.Add(c.Id + (c.Now == null ? "" : "." + c.Now.Id) + (c.Next == null ? "" : "+" + c.Next.Id));
            }
            return string.Join("|", parts);
        }

        void Build()
        {
            content.Children.Clear();
            bars.Clear();
            focus.Clear();
            var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
            if (vm.Featured != null) content.Children.Add(Billboard(vm.Featured, now));
            if (vm.Networks.Count == 0) return;

            content.Children.Add(Title("Networks"));
            var tiles = new StackPanel();
            tiles.Style = RequestUi.Res<Style>("RowStackStyle");
            foreach (var n in vm.Networks) tiles.Children.Add(Tile(n));
            content.Children.Add(new ScrollViewer { Style = RequestUi.Res<Style>("RowScrollerStyle"), Content = tiles });

            foreach (var n in vm.Shelves) content.Children.Add(Shelf(n, now));
        }

        static TextBlock Title(string text) => new TextBlock
        {
            Text = text, Style = RequestUi.Res<Style>("RowTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"),
            Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0),
        };

        static void Open(string networkId) => ShellPage.Current.Go(RouteTable.LiveNetwork, networkId);

        // ---- the billboard ----

        FrameworkElement Billboard(LiveFeatured f, long now)
        {
            var p = f.Programme;
            var c = f.Channel;
            var colour = c.Network == null ? null : c.Network.Colour;
            var ink = RequestUi.Res<Brush>("InkBrush");

            var card = new Grid { Height = 440, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            card.Children.Add(new Border { Background = LiveVisuals.Tint(colour, 40) });
            var art = LiveVisuals.ProgrammeArt(p);
            if (art != null) card.Children.Add(new ArtBox { ImageUrl = art, Bg = colour, Title = "", DecodeWidth = 1280 });
            // a dark fade from the left, so the words read over any picture
            var fade = new LinearGradientBrush { StartPoint = new Windows.Foundation.Point(0, 0.5), EndPoint = new Windows.Foundation.Point(1, 0.5) };
            fade.GradientStops.Add(new GradientStop { Color = Ui.Color(0xF207080D), Offset = 0 });
            fade.GradientStops.Add(new GradientStop { Color = Ui.Color(0xB807080D), Offset = 0.55 });
            fade.GradientStops.Add(new GradientStop { Color = Ui.Color(0x2807080D), Offset = 1 });
            card.Children.Add(new Border { Background = fade });
            RoundedClip.Apply(card, 28);

            var words = new StackPanel { Spacing = 14, Width = 820, HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Bottom, Margin = new Thickness(48, 0, 0, 40) };
            var kicker = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
            kicker.Children.Add(LiveVisuals.LiveBadge());
            kicker.Children.Add(new ChannelLogo { LogoUrl = LiveFormat.Logo(c), Number = LiveVisuals.Initial(c.Name), Width = 72, Height = 48 });
            kicker.Children.Add(new TextBlock { Text = "Channel " + c.Number, Style = RequestUi.Res<Style>("MetaStyle"), VerticalAlignment = VerticalAlignment.Center });
            words.Children.Add(kicker);
            words.Children.Add(LiveVisuals.Text(p.Title, "PageTitleStyle", ink, null, 2));
            words.Children.Add(LiveVisuals.Text(LiveLogic.AiringLine(p, c, LiveFormat.Clock), "BodyStyle", RequestUi.Res<Brush>("Ink2Brush"), null, 2));
            var bar = new LiveBar(p, now) { Width = 600, HorizontalAlignment = HorizontalAlignment.Left };
            bars.Add(bar);
            words.Children.Add(bar);

            var actions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, Margin = new Thickness(0, 8, 0, 0) };
            var watch = new Button { Style = RequestUi.Res<Style>("PrimaryButtonStyle"), Content = "Watch live" };
            watch.Click += (s, e) => LiveFormat.Watch(c.Id);
            focus.Reg("watch", watch);
            actions.Children.Add(watch);
            if (vm.CanRecord)
            {
                var recorded = vm.IsRecorded(p);
                var rec = new Button { Style = RequestUi.Res<Style>("TButtonStyle"), Content = recorded ? "Recording scheduled" : "Record", IsEnabled = !recorded };
                rec.Click += (s, e) => { var _ = vm.RecordAsync(p); };
                focus.Reg("record", rec);
                actions.Children.Add(rec);
            }
            if (c.Network != null && !string.IsNullOrEmpty(c.Network.Id))
            {
                var more = new Button { Style = RequestUi.Res<Style>("TButtonStyle"), Content = "More on " + c.Network.Name };
                var id = c.Network.Id;
                more.Click += (s, e) => Open(id);
                focus.Reg("more", more);
                actions.Children.Add(more);
            }
            words.Children.Add(actions);
            card.Children.Add(words);
            AutomationProperties.SetName(card, "On now: " + p.Title + " on " + c.Name);
            return card;
        }

        // ---- the network tiles and shelves ----

        FrameworkElement Tile(LiveNetwork n)
        {
            var logo = new ChannelLogo { LogoUrl = LiveVisuals.NetworkLogo(n.Logo, n.LogoChannelId), Number = LiveVisuals.Initial(n.Name), Width = 88, Height = 64, HorizontalAlignment = HorizontalAlignment.Left };
            var words = new StackPanel { Spacing = 4, VerticalAlignment = VerticalAlignment.Bottom };
            words.Children.Add(LiveVisuals.Text(n.Name, "BodyStyle", RequestUi.Res<Brush>("InkBrush")));
            words.Children.Add(LiveVisuals.Text(LiveLogic.NetworkCounts(n.ChannelCount, n.OnNowCount), "MetaStyle", RequestUi.Res<Brush>("Ink2Brush")));
            var grid = new Grid { Padding = new Thickness(24), RowSpacing = 16 };
            grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            grid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
            grid.Children.Add(logo);
            Grid.SetRow(words, 1);
            grid.Children.Add(words);
            var face = new Border { Background = LiveVisuals.Tint(n.Colour, 32), CornerRadius = new CornerRadius(20), Child = grid };
            var b = new Button
            {
                Style = RequestUi.Res<Style>("CardButtonStyle"), Width = 300, Height = 188, Content = face,
                HorizontalContentAlignment = HorizontalAlignment.Stretch, VerticalContentAlignment = VerticalAlignment.Stretch,
            };
            AutomationProperties.SetName(b, n.Name + ", " + LiveLogic.NetworkCounts(n.ChannelCount, n.OnNowCount));
            var id = n.Id;
            b.Click += (s, e) => Open(id);
            focus.Reg("tile:" + n.Id, b);
            return b;
        }

        FrameworkElement Shelf(LiveNetwork n, long now)
        {
            var id = n.Id;
            var head = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16 };
            head.Children.Add(new ChannelLogo { LogoUrl = LiveVisuals.NetworkLogo(n.Logo, n.LogoChannelId), Number = LiveVisuals.Initial(n.Name), Width = 72, Height = 48 });
            head.Children.Add(new TextBlock { Text = n.Name, Style = RequestUi.Res<Style>("RowTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), VerticalAlignment = VerticalAlignment.Center });
            head.Children.Add(new TextBlock { Text = "See all " + LiveLogic.ChannelCountLabel(n.ChannelCount), Style = RequestUi.Res<Style>("MetaStyle"), VerticalAlignment = VerticalAlignment.Center });
            head.Children.Add(new TIcon { Glyph = "Chevron", Size = 28, VerticalAlignment = VerticalAlignment.Center, Foreground = RequestUi.Res<Brush>("Ink3Brush") });
            // the title is a "See all" for a mouse; the D-pad uses the card at the end of the row (a stop between rows doubles the presses)
            var title = new Button
            {
                Style = RequestUi.Res<Style>("SectionTitleButtonStyle"), Content = head, IsTabStop = false,
                HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(RequestUi.Gutter - 8, 0, 0, 0),
            };
            AutomationProperties.SetName(title, "See all " + LiveLogic.ChannelCountLabel(n.ChannelCount) + " on " + n.Name);
            title.Click += (s, e) => Open(id);

            var row = new StackPanel();
            row.Style = RequestUi.Res<Style>("RowStackStyle");
            foreach (var c in n.Preview)
            {
                var card = new LiveCardView(c, now, bars.Add);
                focus.Reg("card:" + n.Id + ":" + c.Id, card.Hit);
                row.Children.Add(card);
            }
            if (n.ChannelCount > n.Preview.Count) row.Children.Add(SeeAllCard(n, () => Open(id)));

            var shelf = new StackPanel { Spacing = 4 };
            shelf.Children.Add(title);
            shelf.Children.Add(new ScrollViewer { Style = RequestUi.Res<Style>("RowScrollerStyle"), Content = row });
            return shelf;
        }

        Button SeeAllCard(LiveNetwork n, Action open)
        {
            var words = new StackPanel { Spacing = 12, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
            words.Children.Add(new TIcon { Glyph = "Chevron", Size = 44, HorizontalAlignment = HorizontalAlignment.Center });
            words.Children.Add(new TextBlock { Text = "See all " + n.ChannelCount.ToString("N0"), FontSize = 26, FontWeight = Windows.UI.Text.FontWeights.SemiBold, Foreground = RequestUi.Res<Brush>("InkBrush") });
            var b = new Button
            {
                Style = RequestUi.Res<Style>("CardButtonStyle"), Width = LiveCardView.CardWidth, Height = LiveCardView.ArtHeight, VerticalAlignment = VerticalAlignment.Top,
                Content = new Border { Background = RequestUi.Res<Brush>("SurfaceBrush"), CornerRadius = new CornerRadius(14), Child = words },
            };
            b.Click += (s, e) => open();
            AutomationProperties.SetName(b, "See all " + LiveLogic.ChannelCountLabel(n.ChannelCount) + " on " + n.Name);
            focus.Reg("all:" + n.Id, b);
            return b;
        }
    }
}
