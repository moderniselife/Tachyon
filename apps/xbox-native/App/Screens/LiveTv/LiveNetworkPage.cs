using System;
using System.Collections.Generic;
using System.Collections.Specialized;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Automation;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.LiveScreens
{
    /// <summary>
    /// One network's page (LiveNetwork on the web): its logo, name and counts on the network's colour, chips to jump to another network, a
    /// search and category chips for a big one, then a row per channel: its picture, what is on now with a red line, what is next, Watch and Record.
    /// Channels come a page at a time as the end of the list is reached (IPTV.org alone has thousands). The parameter is the network's id.
    /// </summary>
    public sealed partial class LiveNetworkPage : Page
    {
        const string GeoBlocked = "Geo-blocked";

        readonly StackPanel body = new StackPanel { Spacing = 20, Padding = new Thickness(0, 24, 0, 120) };
        readonly Border head = new Border { Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0), CornerRadius = new CornerRadius(28) };
        readonly ContentControl jumpHost = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Stretch, Visibility = Visibility.Collapsed };
        readonly StackPanel jumpRow = new StackPanel();
        readonly TextBox box = new TextBox
        {
            FontSize = 28, MinHeight = 68, Width = 900, HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0),
            InputScope = new InputScope { Names = { new InputScopeName { NameValue = InputScopeNameValue.Search } } },
            IsSpellCheckEnabled = false, IsTextPredictionEnabled = false, VerticalContentAlignment = VerticalAlignment.Center, Visibility = Visibility.Collapsed,
        };
        readonly ContentControl categoryHost = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Stretch, Visibility = Visibility.Collapsed };
        readonly StackPanel categoryRow = new StackPanel();
        readonly TextBlock notice = new TextBlock
        {
            Style = RequestUi.Res<Style>("MetaStyle"), Foreground = RequestUi.Res<Brush>("AccentBrush"),
            Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0), Visibility = Visibility.Collapsed,
        };
        readonly TextBlock section = new TextBlock
        {
            Style = RequestUi.Res<Style>("RowTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0),
        };
        readonly StackPanel rows = new StackPanel { Spacing = 16 };
        readonly Grid busy = new Grid { Height = 120, Visibility = Visibility.Collapsed, Children = { new Spinner() } };
        readonly ErrorView problem = new ErrorView { Height = 220, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0), Visibility = Visibility.Collapsed };
        readonly TextBlock empty = new TextBlock
        {
            Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("Ink2Brush"),
            Margin = new Thickness(RequestUi.Gutter, 8, RequestUi.Gutter, 0), Visibility = Visibility.Collapsed,
        };
        readonly List<LiveBar> bars = new List<LiveBar>();
        readonly DispatcherTimer refresh = new DispatcherTimer { Interval = TimeSpan.FromSeconds(60) };
        readonly DispatcherTimer typing = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(300) };
        ScrollViewer scroller;
        LiveNetworkVm vm;
        string headFor, jumpFor, categoryFor;
        bool focusedOnce;

        public LiveNetworkPage()
        {
            NavigationCacheMode = NavigationCacheMode.Disabled;
            AutomationProperties.SetName(box, "Find a channel");
            body.Children.Add(head);
            body.Children.Add(jumpHost);
            body.Children.Add(box);
            body.Children.Add(categoryHost);
            body.Children.Add(notice);
            body.Children.Add(section);
            body.Children.Add(rows);
            body.Children.Add(busy);
            body.Children.Add(problem);
            body.Children.Add(empty);
            jumpHost.Content = Chips.Scroller(jumpRow);
            categoryHost.Content = Chips.Scroller(categoryRow);
            scroller = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle"), Content = body };
            Content = scroller;
            scroller.ViewChanged += (s, e) =>
            {
                if (vm != null && scroller.VerticalOffset + scroller.ViewportHeight * 1.5 > scroller.ExtentHeight) { var _ = vm.LoadMoreAsync(); }
            };
            box.TextChanged += (s, e) => { typing.Stop(); typing.Start(); };
            typing.Tick += (s, e) => { typing.Stop(); var _ = vm?.SetQueryAsync(box.Text); };
            problem.Retry += (s, e) => { var _ = vm.ReloadAsync(); };
            refresh.Tick += (s, e) => { var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds(); foreach (var b in bars) b.Update(now); };
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            Open(e.Parameter as string);
            refresh.Start();
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            refresh.Stop();
            typing.Stop();
            Detach();
        }

        void Detach()
        {
            if (vm == null) return;
            vm.PropertyChanged -= OnVm;
            vm.Items.CollectionChanged -= OnItems;
        }

        /// <summary>Shows a network (the first time, and each time a chip jumps to another).</summary>
        void Open(string id)
        {
            Detach();
            vm = new LiveNetworkVm(AppSession.Api, id);
            vm.PropertyChanged += OnVm;
            vm.Items.CollectionChanged += OnItems;
            rows.Children.Clear();
            bars.Clear();
            headFor = jumpFor = categoryFor = null;
            focusedOnce = false;
            typing.Stop();
            box.Text = "";
            Render();
            var start = vm.StartAsync();
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        void OnItems(object sender, NotifyCollectionChangedEventArgs e)
        {
            if (e.Action == NotifyCollectionChangedAction.Add)
            {
                var now = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
                foreach (Channel c in e.NewItems) rows.Children.Add(Row(c, now, rows.Children.Count));
                if (!focusedOnce && rows.Children.Count > 0 && string.IsNullOrEmpty(box.Text))
                {
                    focusedOnce = true;
                    var idle = Dispatcher.RunIdleAsync(a => FocusFirstRow());
                }
            }
            else if (e.Action == NotifyCollectionChangedAction.Reset)
            {
                rows.Children.Clear();
                bars.Clear();
            }
            Render();
        }

        bool FocusFirstRow()
        {
            var first = rows.Children.FirstOrDefault() as Border;
            var watch = first == null ? null : first.Tag as Button;
            return watch != null && watch.Focus(FocusState.Programmatic);
        }

        // ---- the parts that follow the view model ----

        void Render()
        {
            var info = vm.Info;
            var colour = info == null ? null : info.Colour;
            var counts = info == null ? "" : LiveLogic.NetworkCounts(info.ChannelCount, info.OnNowCount);
            var headSignature = info == null ? "-" : info.Id + info.Name + colour + info.Logo + counts;
            if (headSignature != headFor) { headFor = headSignature; BuildHead(info, counts); }

            var jumpSignature = vm.Id + ":" + string.Join(",", vm.Others.Select(n => n.Id));
            if (jumpSignature != jumpFor) { jumpFor = jumpSignature; BuildJump(); }

            var showFilters = vm.ShowFilters;
            box.Visibility = showFilters ? Visibility.Visible : Visibility.Collapsed;
            box.PlaceholderText = "Find a channel in " + (info == null ? "this network" : info.Name);
            var catSignature = vm.Category + "|" + string.Join(",", vm.Categories.Select(c => c.Name));
            if (catSignature != categoryFor) { categoryFor = catSignature; BuildCategories(); }
            categoryHost.Visibility = showFilters && vm.Categories.Count > 1 ? Visibility.Visible : Visibility.Collapsed;

            var filtered = vm.Category != null || !string.IsNullOrWhiteSpace(vm.Query);
            section.Text = (vm.Category ?? "On now") + (filtered ? "  ·  " + vm.Total.ToString("N0") : "");
            notice.Text = vm.Notice ?? "";
            notice.Visibility = vm.Notice == null ? Visibility.Collapsed : Visibility.Visible;
            busy.Visibility = vm.Loading || vm.LoadingMore ? Visibility.Visible : Visibility.Collapsed;
            if (vm.Error != null) { problem.Message = vm.Error; problem.Visibility = Visibility.Visible; }
            else problem.Visibility = Visibility.Collapsed;
            empty.Visibility = vm.IsEmpty ? Visibility.Visible : Visibility.Collapsed;
            empty.Text = string.IsNullOrWhiteSpace(vm.Query) ? "No channels here." : "No channel matches \"" + vm.Query.Trim() + "\".";
        }

        void BuildHead(LiveNetworkDetail info, string counts)
        {
            if (info == null) { head.Child = null; head.Background = null; return; }
            var grid = new Grid { ColumnSpacing = 28, Padding = new Thickness(32, 28, 32, 28) };
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            grid.Children.Add(new ChannelLogo { LogoUrl = LiveVisuals.NetworkLogo(info.Logo, info.LogoChannelId), Number = LiveVisuals.Initial(info.Name), Width = 144, Height = 96 });
            var words = new StackPanel { Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
            words.Children.Add(LiveVisuals.Text(info.Name, "PageTitleStyle", RequestUi.Res<Brush>("InkBrush")));
            words.Children.Add(LiveVisuals.Text(counts, "BodyStyle", RequestUi.Res<Brush>("Ink2Brush")));
            Grid.SetColumn(words, 1);
            grid.Children.Add(words);
            head.Background = LiveVisuals.Tint(info.Colour, 28);
            head.Child = grid;
            AutomationProperties.SetName(head, info.Name + ", " + counts);
        }

        void BuildJump()
        {
            jumpRow.Children.Clear();
            foreach (var n in vm.Others) jumpRow.Children.Add(Chips.Make(n.Id, n.Name, n.Id == vm.Id, OnJump));
            jumpHost.Visibility = vm.Others.Count > 1 ? Visibility.Visible : Visibility.Collapsed;
        }

        void OnJump(object sender, RoutedEventArgs e)
        {
            var id = (string)((FrameworkElement)sender).Tag;
            if (id == vm.Id) { Chips.Select(jumpRow, vm.Id); return; }
            Open(id);
            scroller.ChangeView(null, 0, null, true);
        }

        void BuildCategories()
        {
            categoryRow.Children.Clear();
            categoryRow.Children.Add(Chips.Make("", "All", vm.Category == null, OnCategory));
            var list = vm.Categories.Where(c => c.Name != GeoBlocked).Take(24).Concat(vm.Categories.Where(c => c.Name == GeoBlocked));
            foreach (var c in list) categoryRow.Children.Add(Chips.Make(c.Name, c.Name + "  " + c.Count.ToString("N0"), vm.Category == c.Name, OnCategory));
        }

        void OnCategory(object sender, RoutedEventArgs e)
        {
            var name = (string)((FrameworkElement)sender).Tag;
            // pressing the lit chip again goes back to everything
            var _ = vm.ChooseCategoryAsync(string.IsNullOrEmpty(name) || name == vm.Category ? null : name);
        }

        // ---- a channel's row ----

        /// <summary>The row's Tag is its Watch button (the first one gets focus when the list arrives).</summary>
        FrameworkElement Row(Channel c, long now, int index)
        {
            var airing = LiveLogic.Airing(c, now);
            var colour = c.Network == null ? null : c.Network.Colour;
            var ink = RequestUi.Res<Brush>("InkBrush");
            var grid = new Grid { ColumnSpacing = 28 };
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            var art = LiveVisuals.ProgrammeArt(airing);
            var face = new Grid { Width = 280, Height = 157.5, VerticalAlignment = VerticalAlignment.Center };
            face.Children.Add(new Border { Background = LiveVisuals.Tint(colour, 40) });
            if (art != null) face.Children.Add(new ArtBox { ImageUrl = art, Bg = colour, Title = "", DecodeWidth = 640 });
            face.Children.Add(new ChannelLogo
            {
                LogoUrl = LiveFormat.Logo(c), Number = LiveVisuals.Initial(c.Name),
                Width = art == null ? 140 : 64, Height = art == null ? 90 : 44,
                HorizontalAlignment = art == null ? HorizontalAlignment.Center : HorizontalAlignment.Left,
                VerticalAlignment = art == null ? VerticalAlignment.Center : VerticalAlignment.Top,
                Margin = art == null ? new Thickness(0) : new Thickness(10),
            });
            if (airing != null)
            {
                var bar = new LiveBar(airing, now) { VerticalAlignment = VerticalAlignment.Bottom };
                bars.Add(bar);
                face.Children.Add(bar);
            }
            RoundedClip.Apply(face, 14);
            grid.Children.Add(face);

            var words = new StackPanel { Spacing = 4, VerticalAlignment = VerticalAlignment.Center };
            var kicker = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 14 };
            if (airing != null)
            {
                kicker.Children.Add(LiveVisuals.LiveBadge());
                var stop = LiveTime.Parse(airing.Stop);
                if (stop.HasValue) kicker.Children.Add(new TextBlock { Text = "until " + LiveFormat.Clock(stop.Value), Style = RequestUi.Res<Style>("MetaStyle"), VerticalAlignment = VerticalAlignment.Center });
            }
            else kicker.Children.Add(new TextBlock { Text = "No guide data", Style = RequestUi.Res<Style>("MetaStyle") });
            words.Children.Add(kicker);
            if (airing != null)
            {
                words.Children.Add(LiveVisuals.Text(airing.Title, "RowTitleStyle", ink));
                var sub = string.IsNullOrWhiteSpace(airing.Subtitle) ? airing.EpisodeNum : airing.Subtitle;
                if (!string.IsNullOrWhiteSpace(sub)) words.Children.Add(LiveVisuals.Text(sub, "MetaStyle", RequestUi.Res<Brush>("Ink2Brush")));
            }
            var line = LiveLogic.ChannelLabel(c) + (string.IsNullOrWhiteSpace(c.Region) ? "" : "  ·  " + c.Region) + (string.IsNullOrWhiteSpace(c.TunerName) ? "" : "  ·  " + c.TunerName);
            words.Children.Add(LiveVisuals.Text(line, "MetaStyle", RequestUi.Res<Brush>("Ink3Brush")));
            var next = c.Next == null ? null : LiveTime.Parse(c.Next.Start);
            if (c.Next != null) words.Children.Add(LiveVisuals.Text("Then" + (next.HasValue ? " at " + LiveFormat.Clock(next.Value) : "") + ": " + c.Next.Title, "MetaStyle", RequestUi.Res<Brush>("Ink2Brush")));
            Grid.SetColumn(words, 1);
            grid.Children.Add(words);

            var actions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, VerticalAlignment = VerticalAlignment.Center };
            var watch = new Button { Style = RequestUi.Res<Style>("PrimaryButtonStyle"), Content = "Watch" };
            AutomationProperties.SetName(watch, "Watch " + c.Name);
            watch.Click += (s, e) => LiveFormat.Watch(c.Id);
            // reaching the last rows by the D-pad brings the next page in
            watch.GotFocus += (s, e) => { if (vm != null && vm.NeedsMore(index)) { var _ = vm.LoadMoreAsync(); } };
            actions.Children.Add(watch);
            if (vm.CanRecord && airing != null)
            {
                var recorded = vm.IsRecorded(airing);
                var rec = new Button { Style = RequestUi.Res<Style>("TButtonStyle"), Content = recorded ? "Recording" : "Record", IsEnabled = !recorded };
                AutomationProperties.SetName(rec, "Record " + airing.Title);
                rec.Click += async (s, e) =>
                {
                    watch.Focus(FocusState.Programmatic);
                    rec.IsEnabled = false;
                    await vm.RecordAsync(airing);
                    var done = vm.IsRecorded(airing);
                    rec.Content = done ? "Recording" : "Record";
                    rec.IsEnabled = !done;
                };
                actions.Children.Add(rec);
            }
            Grid.SetColumn(actions, 2);
            grid.Children.Add(actions);

            return new Border
            {
                Background = LiveVisuals.Tint(colour, 16), CornerRadius = new CornerRadius(24), Padding = new Thickness(20),
                Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0), Child = grid, Tag = watch,
            };
        }
    }
}
