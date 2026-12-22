using System;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.RequestScreens
{
    /// <summary>
    /// Requests (RequestsScreen in Android's RequestsScreen.kt): find a film or series by name, ask for it, and see where this
    /// account's requests stand. Search's "Request it" opens it with the text typed there (the navigation parameter, a string).
    /// With Music and Books tabs (when the server has them), as on Android TV: MusicBookUi builds those two.
    /// </summary>
    public sealed partial class RequestsPage : Page
    {
        readonly TextBox box = new TextBox
        {
            PlaceholderText = "Find a film or series to request", FontSize = 30, MinHeight = 72, Width = 1100, HorizontalAlignment = HorizontalAlignment.Left,
            IsSpellCheckEnabled = false, IsTextPredictionEnabled = false, VerticalContentAlignment = VerticalAlignment.Center,
        };
        readonly StackPanel body = new StackPanel { Spacing = 20, Padding = new Thickness(0, 0, 0, 120) };
        readonly RequestUi.FocusKeeper focus = new RequestUi.FocusKeeper();
        readonly StackPanel tabs = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 12) };
        RequestsVm vm;
        bool settingText;
        /// <summary>While something is being imported, looks again every few seconds.</summary>
        readonly Windows.UI.Xaml.DispatcherTimer importTimer = new Windows.UI.Xaml.DispatcherTimer { Interval = System.TimeSpan.FromSeconds(5) };

        public RequestsPage()
        {
            NavigationCacheMode = NavigationCacheMode.Disabled;
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(box, "Find a film or series to request");
            importTimer.Tick += (s, e) => { if (vm != null && vm.IsMusic && vm.MusicVm.Import.AnyBusy) _ = vm.MusicVm.Import.RefreshAsync(); };
            box.TextChanged += OnTextChanged;
            box.KeyDown += OnBoxKeyDown;

            var search = new Button { Style = RequestUi.Res<Style>("TButtonStyle"), Content = "Search", VerticalAlignment = VerticalAlignment.Center };
            search.Click += (s, e) => { if (vm != null) _ = vm.OnQueryAsync(box.Text, true); };

            var bar = new Grid { Margin = new Thickness(RequestUi.Gutter, 24, RequestUi.Gutter, 16), ColumnSpacing = 16 };
            bar.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            bar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            bar.Children.Add(box);
            Grid.SetColumn(search, 1);
            bar.Children.Add(search);

            var title = new TextBlock { Text = "Requests", Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), Margin = new Thickness(RequestUi.Gutter, 24, RequestUi.Gutter, 0) };
            var scroll = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle"), Content = body };
            var root = new Grid();
            root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
            root.Children.Add(title);
            Grid.SetRow(tabs, 1);
            root.Children.Add(tabs);
            Grid.SetRow(bar, 2);
            root.Children.Add(bar);
            Grid.SetRow(scroll, 3);
            root.Children.Add(scroll);
            Content = root;
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            Detach();
            var text = (e.Parameter as string ?? "").Trim();
            vm = new RequestsVm(AppSession.Api, text);
            vm.PropertyChanged += OnVm;
            importTimer.Start();
            settingText = true;
            box.Text = text;
            settingText = false;
            Render();
            _ = vm.StartAsync();
            if (text.Length == 0)
            {
                var idle = Dispatcher.RunIdleAsync(a => box.Focus(FocusState.Programmatic));
            }
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e) => Detach();

        void Detach()
        {
            importTimer.Stop();
            if (vm != null) vm.PropertyChanged -= OnVm;
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        void OnTextChanged(object sender, TextChangedEventArgs e)
        {
            if (!settingText && vm != null) _ = vm.OnQueryAsync(box.Text);
        }

        void OnBoxKeyDown(object sender, KeyRoutedEventArgs e)
        {
            if (e.Key == VirtualKey.Enter && vm != null) { e.Handled = true; _ = vm.OnQueryAsync(box.Text, true); }
        }

        // ---- the page ----

        void Render()
        {
            var keep = focus.Current();
            focus.Clear();
            body.Children.Clear();
            RenderTabs();

            if (vm.Off)
            {
                body.Children.Add(RequestUi.Note("Requests aren't set up on this server. An admin can connect Seerr under Admin > Requests."));
                return;
            }
            if (vm.IsMusic)
            {
                MusicBookUi.Music(vm.MusicVm, body, focus, id => ShellPage.Current?.Go(RequestRoutes.MusicArtist, id), id => ShellPage.Current?.Go(RequestRoutes.MusicAlbum, id),
                    x => _ = vm.OnQueryAsync(box.Text, true));
                Restore(keep);
                return;
            }
            if (vm.IsBooks)
            {
                MusicBookUi.Books(vm.BooksVm, body, focus, x => _ = vm.OnQueryAsync(box.Text, true));
                Restore(keep);
                return;
            }
            if (vm.Status != null && !vm.Status.CanRequest)
                body.Children.Add(RequestUi.Note("This profile can browse but can't request."));
            if (vm.Error != null) body.Children.Add(RequestUi.Note(vm.Error));

            BuildResults();

            body.Children.Add(new TextBlock
            {
                Text = "Your requests", Style = RequestUi.Res<Style>("RowTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"),
                Margin = new Thickness(RequestUi.Gutter, 16, RequestUi.Gutter, 0),
            });
            BuildMine();

            Restore(keep);
        }

        void Restore(string keep)
        {
            if (keep != null) { var idle = Dispatcher.RunIdleAsync(a => focus.Restore(keep)); }
        }

        /// <summary>Films &amp; series, Music and Books, when the server has music or books (the search box keeps its text across them).</summary>
        void RenderTabs()
        {
            tabs.Children.Clear();
            var hint = vm.IsMusic ? "Find an artist or album to request" : vm.IsBooks ? "Find a book to request" : "Find a film or series to request";
            box.PlaceholderText = hint;
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(box, hint);
            tabs.Visibility = vm.HasTabs && !vm.Off ? Visibility.Visible : Visibility.Collapsed;
            if (tabs.Visibility == Visibility.Collapsed) return;
            AddTab("Films & series", "", !vm.IsMusic && !vm.IsBooks);
            if (vm.Status.Music) AddTab("Music", "music", vm.IsMusic);
            if (vm.Status.Books) AddTab("Books", "books", vm.IsBooks);
        }

        void AddTab(string label, string section, bool on)
        {
            var tab = RequestUi.Pill(label, () => { if (vm.Section != section) _ = vm.ShowAsync(section); }, on);
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(tab, label + (on ? ", selected" : ""));
            focus.Reg("tab:" + section, tab);
            tabs.Children.Add(tab);
        }

        void BuildResults()
        {
            switch (vm.State)
            {
                case RequestSearchState.Loading:
                    body.Children.Add(RequestUi.Note("Searching…"));
                    break;
                case RequestSearchState.Failed:
                    var failed = new ErrorView { Message = vm.SearchError ?? "", Height = 240, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
                    failed.Retry += (s, e) => _ = vm.OnQueryAsync(box.Text, true);
                    body.Children.Add(failed);
                    break;
                case RequestSearchState.Done:
                    if (vm.Results == null || vm.Results.Count == 0) body.Children.Add(RequestUi.Note("No matches."));
                    else foreach (var h in vm.Results) body.Children.Add(HitRow(h));
                    break;
            }
        }

        FrameworkElement HitRow(OutsideHit h)
        {
            var text = new StackPanel { Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(new TextBlock
            {
                Text = h.Title, Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), TextWrapping = TextWrapping.NoWrap,
                TextTrimming = TextTrimming.CharacterEllipsis,
            });
            text.Children.Add(new TextBlock { Text = RequestLogic.Meta(h.Year, h.MediaType), Style = RequestUi.Res<Style>("MetaStyle") });
            if (!string.IsNullOrWhiteSpace(h.Overview))
                text.Children.Add(new TextBlock
                {
                    Text = h.Overview, Style = RequestUi.Res<Style>("MetaStyle"), MaxLines = 3, TextWrapping = TextWrapping.WrapWholeWords, TextTrimming = TextTrimming.CharacterEllipsis,
                });

            var inner = new Grid { ColumnSpacing = 24 };
            inner.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            inner.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            inner.Children.Add(RequestUi.Thumb(h.Poster, h.Title, 96, 144, 200));
            Grid.SetColumn(text, 1);
            inner.Children.Add(text);
            var hit = new Button { Style = RequestUi.Res<Style>("CardButtonStyle"), Content = inner, HorizontalAlignment = HorizontalAlignment.Stretch };
            hit.Click += (s, e) =>
            {
                if (h.TitleId != null) RequestUi.OpenTitle(h.TitleId);
                else RequestUi.OpenTmdb(h.MediaType, h.TmdbId);
            };
            focus.Reg("hit:" + RequestLogic.Key(h), hit);

            var row = new Grid { ColumnSpacing = 24, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.Children.Add(hit);

            FrameworkElement action = null;
            var label = vm.ButtonLabel(h);
            var done = vm.DoneLabel(h);
            if (h.TitleId != null)
            {
                var id = h.TitleId;
                var watch = RequestUi.Pill("Watch now", () => RequestUi.OpenTitle(id));
                focus.Reg("act:" + RequestLogic.Key(h), watch);
                action = watch;
            }
            else if (label != null)
            {
                var ask = RequestUi.Pill(label, () => _ = vm.RequestAsync(h), true, vm.Pending == null);
                focus.Reg("act:" + RequestLogic.Key(h), ask);
                action = ask;
            }
            else if (done != null) action = RequestUi.StatusDot("accent", done);
            if (action != null)
            {
                Grid.SetColumn(action, 1);
                row.Children.Add(action);
            }
            return row;
        }

        void BuildMine()
        {
            if (vm.Mine == null)
            {
                body.Children.Add(vm.MineError != null ? (UIElement)RequestUi.Note(vm.MineError) : RequestUi.Note("Loading…"));
                return;
            }
            if (vm.Mine.Count == 0)
            {
                body.Children.Add(RequestUi.Note("Nothing requested yet."));
                return;
            }
            foreach (var r in vm.Mine)
            {
                var mine = r;
                UIElement extra = null;
                if (mine.TitleId == null)
                {
                    var remove = RequestUi.Pill("Remove", () => _ = vm.CancelAsync(mine), false);
                    focus.Reg("rm:" + mine.Id, remove);
                    extra = remove;
                }
                else
                {
                    var id = mine.TitleId;
                    var watch = RequestUi.Pill("Watch", () => RequestUi.OpenTitle(id));
                    focus.Reg("watch:" + mine.Id, watch);
                    extra = watch;
                }
                body.Children.Add(RequestUi.RequestLine(mine, null, extra));
            }
        }
    }
}
