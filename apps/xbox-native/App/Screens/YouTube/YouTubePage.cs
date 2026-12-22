using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Windows.System;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.YouTubeScreens
{
    /// <summary>
    /// The YouTube section (YouTubeScreen in Android's ui/YouTube.kt): a search box, Home and the account's feeds as chips, and
    /// Continue watching, Subscriptions and Recommended on Home. A video opens the player. Before YouTube is signed in (a TV has
    /// no way to paste cookies) it says where to sign in, and Check again asks once more.
    /// </summary>
    public sealed partial class YouTubePage : Page
    {
        readonly ScrollViewer scroll = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle") };
        readonly StackPanel body = new StackPanel { Spacing = 28, Padding = new Thickness(0, 24, 0, 120) };
        readonly TextBox box = new TextBox
        {
            PlaceholderText = "Search YouTube", FontSize = 30, MinHeight = 72, Width = 1100, HorizontalAlignment = HorizontalAlignment.Left,
            InputScope = new InputScope { Names = { new InputScopeName(InputScopeNameValue.Search) } },
            IsSpellCheckEnabled = false, IsTextPredictionEnabled = false, VerticalContentAlignment = VerticalAlignment.Center,
        };
        readonly Button go = RequestUi.Pill("Search", null, false);
        readonly StackPanel chipRow = new StackPanel();
        readonly ContentControl content = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Stretch, IsTabStop = false };
        readonly RequestUi.FocusKeeper focus = new RequestUi.FocusKeeper();
        YouTubeVm vm;
        LandscapeCard firstCard;
        string chipsFor;
        bool focusedOnce;

        public YouTubePage()
        {
            NavigationCacheMode = NavigationCacheMode.Enabled;
            body.Children.Add(new TextBlock { Text = "YouTube", Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), Margin = new Thickness(RequestUi.Gutter, 0, 0, 0) });
            var search = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            search.Children.Add(box);
            search.Children.Add(go);
            body.Children.Add(search);
            body.Children.Add(RequestUi.Pad(Chips.Scroller(chipRow)));
            body.Children.Add(content);
            scroll.Content = body;
            Content = scroll;
            AutomationName(box, "Search YouTube");
            box.KeyDown += (s, e) => { if (e.Key == VirtualKey.Enter) { e.Handled = true; Search(); } };
            go.Click += (s, e) => Search();
            SetSearchVisible(false);
        }

        static void AutomationName(DependencyObject el, string name) => Windows.UI.Xaml.Automation.AutomationProperties.SetName(el, name);

        void SetSearchVisible(bool on)
        {
            var v = on ? Visibility.Visible : Visibility.Collapsed;
            box.Visibility = v;
            go.Visibility = v;
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            if (vm != null) return; // coming back from a video: everything is as it was
            vm = new YouTubeVm(AppSession.Api);
            vm.PropertyChanged += OnVm;
            Render();
            _ = vm.StartAsync();
        }

        void Search()
        {
            var q = box.Text;
            if (!string.IsNullOrWhiteSpace(q)) _ = vm.SearchAsync(q);
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        void Render()
        {
            var keep = focus.Current();
            focus.Clear();
            firstCard = null;
            if (vm.Status == null) { content.Content = Busy(); return; }
            if (vm.Unavailable != null) { SetSearchVisible(false); chipRow.Children.Clear(); chipsFor = null; content.Content = Unavailable(); FocusLater(null); return; }
            SetSearchVisible(true);
            BuildChips();
            content.Content = vm.Error != null ? Problem() : vm.Loading && IsEmptyView() ? Busy() : Results();
            FocusLater(keep);
        }

        bool IsEmptyView() => vm.ShowingHome ? vm.Home == null : vm.List == null;

        void FocusLater(string keep)
        {
            if (keep != null) { var idle = Dispatcher.RunIdleAsync(a => focus.Restore(keep)); return; }
            if (!focusedOnce && !vm.Loading)
            {
                focusedOnce = true;
                var card = firstCard;
                var idle = Dispatcher.RunIdleAsync(a => { if (!focus.FocusFirst() && !(card != null && card.Focus())) box.Focus(FocusState.Programmatic); });
            }
        }

        void BuildChips()
        {
            var signature = vm.Query + "|" + vm.HasFeeds;
            if (signature != chipsFor)
            {
                chipsFor = signature;
                chipRow.Children.Clear();
                if (!string.IsNullOrWhiteSpace(vm.Query))
                    chipRow.Children.Add(Chips.Make("clear", "“" + vm.Query + "” ✕", true, (s, e) => { box.Text = ""; _ = vm.ShowAsync(null); }));
                else
                {
                    chipRow.Children.Add(Chips.Make("home", "Home", vm.Feed == null, (s, e) => _ = vm.ShowAsync(null)));
                    if (vm.HasFeeds)
                        foreach (var f in YouTubeFeed.All)
                        {
                            var feed = f;
                            chipRow.Children.Add(Chips.Make(f.Path, f.Label, vm.Feed == f, (s, e) => _ = vm.ShowAsync(feed)));
                        }
                }
            }
            Chips.Select(chipRow, string.IsNullOrWhiteSpace(vm.Query) ? (vm.Feed == null ? "home" : vm.Feed.Path) : "clear");
        }

        FrameworkElement Busy()
        {
            var g = new Grid { Height = 240 };
            g.Children.Add(new Spinner());
            return g;
        }

        FrameworkElement Problem()
        {
            var err = new ErrorView { Message = vm.Error, Height = 300, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            err.Retry += (s, e) => _ = vm.StartAsync();
            return err;
        }

        FrameworkElement Unavailable()
        {
            var panel = new StackPanel { Spacing = 20, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0), MaxWidth = 1100, HorizontalAlignment = HorizontalAlignment.Left };
            panel.Children.Add(new TextBlock { Text = vm.Unavailable, Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), TextWrapping = TextWrapping.WrapWholeWords });
            if (!vm.Status.Restricted)
            {
                panel.Children.Add(new TextBlock
                {
                    Text = "To sign in, open Tachyon on your phone, computer or the web, go to Settings, then YouTube, and add your YouTube cookies.",
                    Style = RequestUi.Res<Style>("MetaStyle"), TextWrapping = TextWrapping.WrapWholeWords,
                });
                if (!string.IsNullOrEmpty(vm.Status.Error))
                    panel.Children.Add(new TextBlock { Text = vm.Status.Error, Style = RequestUi.Res<Style>("MetaStyle"), Foreground = RequestUi.Res<Brush>("WaitBrush"), TextWrapping = TextWrapping.WrapWholeWords });
                var again = RequestUi.Pill("Check again", () => _ = vm.StartAsync());
                again.HorizontalAlignment = HorizontalAlignment.Left;
                focus.Reg("again", again);
                panel.Children.Add(again);
            }
            return panel;
        }

        FrameworkElement Results()
        {
            var stack = new StackPanel { Spacing = 36 };
            if (vm.ShowingHome)
            {
                var d = vm.Home;
                if (d == null) return stack;
                if (d.Continue.Count > 0) stack.Children.Add(Row("Continue watching", d.Continue, 20));
                if (d.Account != null) AddSection(stack, "Subscriptions", d.Subscriptions, 12);
                AddSection(stack, "Recommended", d.Recommended, 24);
            }
            else if (vm.List != null)
            {
                if (vm.List.Count == 0)
                    stack.Children.Add(RequestUi.Note(!string.IsNullOrWhiteSpace(vm.Query) ? "No YouTube videos found for “" + vm.Query + "”." : "Nothing here yet."));
                else
                {
                    var flow = YouTubeCards.Flow(vm.List);
                    if (firstCard == null && flow.Children.Count > 0) firstCard = flow.Children[0] as LandscapeCard;
                    stack.Children.Add(flow);
                }
            }
            return stack;
        }

        void AddSection(StackPanel stack, string title, YouTubeSection s, int limit)
        {
            if (!string.IsNullOrEmpty(s.Error))
            {
                stack.Children.Add(RequestUi.Heading(title));
                stack.Children.Add(new TextBlock { Text = s.Error, Style = RequestUi.Res<Style>("MetaStyle"), Foreground = RequestUi.Res<Brush>("WaitBrush"), Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0), TextWrapping = TextWrapping.WrapWholeWords });
            }
            else if (s.Items.Count == 0)
            {
                stack.Children.Add(RequestUi.Heading(title));
                stack.Children.Add(RequestUi.Note("Nothing here yet."));
            }
            else stack.Children.Add(Row(title, s.Items, limit));
        }

        SectionRow Row(string title, System.Collections.Generic.IList<YouTubeItem> items, int limit)
        {
            var row = YouTubeCards.Row(title, items, limit);
            if (firstCard == null)
            {
                var stack = (StackPanel)((ScrollViewer)row.Content).Content;
                firstCard = stack.Children.Count > 0 ? stack.Children[0] as LandscapeCard : null;
            }
            return row;
        }
    }
}
