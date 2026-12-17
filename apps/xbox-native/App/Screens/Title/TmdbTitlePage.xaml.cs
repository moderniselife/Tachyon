using Tachyon.XboxNative.Player;
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Core;
using Windows.UI.Text;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.Titles
{
    /// <summary>
    /// The full page for a film or show the library does not have: a chart entry, a search match, something on My List
    /// waiting to arrive (TmdbTitleScreen.kt and VmsTmdb.kt; Apple's TmdbTitleView.swift). The same look as a title the
    /// library has, with Request, Trailer and My List and, for a show, every season with its episodes, each requestable;
    /// then Cast, Crew, About and More like this. The route parameter is <see cref="TitleRoutes.TmdbArg"/> ("tv:1399").
    /// If the library turns out to have it, the page opens that title instead.
    /// </summary>
    public sealed partial class TmdbTitlePage : Page
    {
        readonly FocusMemory focus = new FocusMemory();
        readonly TitleBackdrop backdrop = new TitleBackdrop();
        readonly StackPanel column = new StackPanel { Spacing = 20 };
        readonly HashSet<int> open = new HashSet<int>();
        TmdbTitleVm vm;
        PropertyChangedEventHandler onVm;
        FrameworkElement poster;
        string posterFor;
        bool renderQueued, rendered, cameBack, redirected;

        public TmdbTitlePage()
        {
            InitializeComponent();
            BackdropHost.Children.Add(backdrop);
            backdrop.Scrim = 0.8; // Android uses a fixed 80 % here: TMDB art is not sampled
            column.Padding = new Thickness(Parts.Pad, 48, Parts.Pad, 240);
            column.Margin = new Thickness(0, 192, 0, 0);
            Sheet.Children.Add(column);
            Error.Retry += (s, e) =>
            {
                Error.Visibility = Visibility.Collapsed;
                Loading.Visibility = Visibility.Visible;
                var _ = vm.LoadAsync();
            };
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            cameBack = e.NavigationMode == NavigationMode.Back;
            ShellPage.Current?.SetBarVisible(false);
            if (!TitleRoutes.TryParseTmdbArg(e.Parameter as string, out var media, out var tmdbId)) { ShowError("That title can't be opened."); return; }
            vm = new TmdbTitleVm(AppSession.Api, media, tmdbId);
            onVm = (s, a) => QueueRender();
            vm.PropertyChanged += onVm;
            var load = vm.LoadAsync();
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            if (vm != null) vm.PropertyChanged -= onVm;
            ShellPage.Current?.SetBarVisible(true);
        }

        void ShowError(string message)
        {
            Loading.Visibility = Visibility.Collapsed;
            Scroller.Visibility = Visibility.Collapsed;
            Error.Message = message;
            Error.Visibility = Visibility.Visible;
            Error.FocusRetry();
        }

        void QueueRender()
        {
            if (renderQueued) return;
            renderQueued = true;
            var _ = Dispatcher.RunAsync(CoreDispatcherPriority.Normal, Render);
        }

        void Render()
        {
            renderQueued = false;
            var t = vm?.Detail;
            if (t == null)
            {
                if (vm != null && vm.DetailError != null) ShowError(vm.DetailError);
                else Loading.Visibility = Visibility.Visible;
                return;
            }
            if (t.TitleId != null)
            {
                // the library has it after all: its own page opens (going back from there must not bounce here again)
                if (redirected) return;
                redirected = true;
                Scroller.Visibility = Visibility.Collapsed;
                Loading.Visibility = Visibility.Visible;
                if (cameBack) ShellPage.Current.GoBack();
                else ShellPage.Current.Go(RouteTable.Title, t.TitleId);
                return;
            }
            Loading.Visibility = Visibility.Collapsed;
            Error.Visibility = Visibility.Collapsed;
            Scroller.Visibility = Visibility.Visible;

            var key = focus.Current();
            focus.Clear();
            column.Children.Clear();
            BuildArt(t);

            var st = vm.State;
            var canAsk = vm.CanRequest || st.Requested != TmdbRequestState.Who.None;

            column.Children.Add(BuildTitleRow(t));
            var requestedOrListed = (st.Requested != TmdbRequestState.Who.None || st.OnList) && vm.RequestStatus != "pending";
            column.Children.Add(Parts.StatusDot(Ui.Resource<Brush>(requestedOrListed ? "ReadyBrush" : "WaitBrush"), st.Status));
            column.Children.Add(BuildButtons(t, st, canAsk));
            if (!string.IsNullOrEmpty(vm.Message)) column.Children.Add(Parts.Text(vm.Message, 26, Ui.Resource<Brush>("WaitBrush")));
            if (vm.Status != null && !vm.Status.Enabled)
                column.Children.Add(Parts.Text("Requests aren't set up on this server: ask the admin to add it.", 25, Parts.Ink2));
            else if (st.Requested == TmdbRequestState.Who.None && !st.OnList)
                column.Children.Add(Parts.Text("My List: you'll get a notification when it arrives.", 25, Parts.Ink2));
            if (!string.IsNullOrWhiteSpace(t.Facts.Tagline)) column.Children.Add(Parts.Text(t.Facts.Tagline, 30, Parts.Ink2, italic: true));
            if (!string.IsNullOrWhiteSpace(t.Overview))
            {
                var overview = Parts.Text(t.Overview, 30, Parts.Ink2, lineHeight: 44, maxLines: 6);
                overview.MaxWidth = 1280;
                overview.HorizontalAlignment = HorizontalAlignment.Left;
                column.Children.Add(overview);
            }

            if (t.IsShow && t.Seasons.Count > 0) AddSeasons(t);
            if (t.Cast.Count > 0) column.Children.Add(Parts.PeopleRow("Cast", t.Cast, "cast"));
            if (t.Crew.Count > 0) column.Children.Add(Parts.PeopleRow("Crew", t.Crew, "crew"));
            var about = Parts.About(TitleLogic.AboutRows(t), t.Facts.ImdbId);
            if (about != null) column.Children.Add(about);
            if (t.MoreLikeThis.Count > 0) column.Children.Add(Parts.MoreLikeThis(t.MoreLikeThis, OpenMore));

            Sheet.UpdateLayout(); // focus can only move to controls that have been laid out
            if (!rendered) focus.RestoreOrFirst(null, canAsk ? "request" : "trailer");
            else if (key != null) { if (!focus.Restore(key, canAsk ? "request" : "trailer")) focus.RestoreOrFirst(null, canAsk ? "request" : "trailer"); }
            else if (Windows.UI.Xaml.Input.FocusManager.GetFocusedElement() == null) focus.RestoreOrFirst(null, canAsk ? "request" : "trailer");
            rendered = true;
        }

        void BuildArt(TmdbTitle t)
        {
            // TMDB's pictures are absolute addresses: the library's token never goes with them
            backdrop.SetArt(Parts.Remote(t.Backdrop ?? t.Poster));
            if (posterFor == t.TmdbId.ToString()) return;
            if (poster != null) Sheet.Children.Remove(poster);
            poster = null;
            posterFor = t.TmdbId.ToString();
            if (t.Poster == null) return;
            poster = Parts.Art(Parts.Remote(t.Poster), "#1A1E2A", t.Title, 240, 360, 28, 400);
            poster.HorizontalAlignment = HorizontalAlignment.Left;
            poster.VerticalAlignment = VerticalAlignment.Top;
            poster.Margin = new Thickness(Parts.Pad, 80, 0, 0);
            Sheet.Children.Add(poster);
        }

        FrameworkElement BuildTitleRow(TmdbTitle t)
        {
            var hasPoster = t.Poster != null;
            var row = new Grid { MinHeight = hasPoster ? 224 : 0 };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(hasPoster ? 272 : 0) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var words = new StackPanel { Spacing = 16 };
            words.Children.Add(Parts.Text(t.Title, 88, Parts.Ink, FontWeights.Bold, 92, spacing: -20));
            var meta = TitleLogic.TmdbMetaLine(t);
            if (!string.IsNullOrWhiteSpace(meta)) words.Children.Add(Parts.Text(meta, 28, Parts.Ink2));
            var score = t.Rating ?? t.Ratings?.Tmdb;
            if (score != null) words.Children.Add(Parts.Text("★ " + score.Value.ToString("0.0", System.Globalization.CultureInfo.InvariantCulture) + " TMDB", 26, Parts.Ink2, FontWeights.SemiBold));
            Grid.SetColumn(words, 1);
            row.Children.Add(words);
            return row;
        }

        FrameworkElement BuildButtons(TmdbTitle t, TmdbRequestState st, bool canAsk)
        {
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 20, Padding = new Thickness(8, 20, 8, 20) };
            if (canAsk)
            {
                var label = vm.Busy == "all" ? "One moment…" : st.Primary;
                var request = Parts.Primary(label, null, (s, e) => { var _ = vm.RequestAllAsync(); }, "request");
                request.IsEnabled = !st.PrimaryDone && vm.Busy == null;
                row.Children.Add(focus.Track(request));
            }
            var trailer = canAsk ? Parts.Secondary("Trailer", (s, e) => OnTrailer(), "trailer") : Parts.Primary("Trailer", null, (s, e) => OnTrailer(), "trailer");
            row.Children.Add(focus.Track(trailer));
            row.Children.Add(focus.Track(Parts.Toggle(st.OnList ? "✓ My List" : "+ My List", st.OnList, (s, e) => { var _ = vm.SetListAsync(!st.OnList); }, "mylist")));
            return row;
        }

        void AddSeasons(TmdbTitle t)
        {
            var head = new Grid { Margin = new Thickness(0, 24, 0, 0), ColumnSpacing = 24 };
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            head.Children.Add(Parts.Heading("Seasons"));
            if (vm.WholeRequested)
            {
                var done = Parts.Text("Requested", 26, Parts.Ink2, FontWeights.SemiBold);
                done.VerticalAlignment = VerticalAlignment.Center;
                Grid.SetColumn(done, 1);
                head.Children.Add(done);
            }
            else if (vm.CanRequest)
            {
                var all = Parts.Secondary(vm.Busy == "all" ? "Requesting…" : "Request all", (s, e) => { var _ = vm.RequestAllAsync(); }, "request-all");
                Grid.SetColumn(all, 1);
                head.Children.Add(focus.Track(all));
            }
            column.Children.Add(head);
            foreach (var s in t.Seasons) column.Children.Add(SeasonBlock(s));
        }

        /// <summary>A season: choose it to see its episodes; Request asks for the whole season.</summary>
        FrameworkElement SeasonBlock(TmdbSeason s)
        {
            var number = s.Number;
            var expanded = open.Contains(number);
            var name = TitleLogic.SeasonName(s);
            var report = vm.Report?.Seasons.FirstOrDefault(x => x.Number == number);
            var detail = string.Join(" · ", new[] { s.EpisodeCount > 0 ? TitleLogic.Episodes(s.EpisodeCount) : null, string.IsNullOrWhiteSpace(s.AirDate) ? null : s.AirDate }.Where(x => x != null));

            var lead = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, VerticalAlignment = VerticalAlignment.Center };
            lead.Children.Add(new TIcon { Glyph = expanded ? "Down" : "Chevron", Size = 32, Foreground = Parts.Ink2, VerticalAlignment = VerticalAlignment.Center });
            if (!string.IsNullOrWhiteSpace(s.Poster)) lead.Children.Add(Parts.Art(Parts.Remote(s.Poster), "#1A1E2A", null, 88, 132, 12, 200));

            var block = new StackPanel { Spacing = 12 };
            block.Children.Add(Parts.RequestRow(
                name, detail, vm.SeasonRequested(number), vm.Busy == "S" + number, false, vm.CanRequest, lead,
                (sender, e) => { var _ = vm.RequestSeasonAsync(number); },
                (sender, e) => { if (!open.Add(number)) open.Remove(number); QueueRender(); },
                "season:" + number, focus));

            if (expanded)
            {
                var inner = new StackPanel { Spacing = 12, Margin = new Thickness(0, 8, 0, 0) };
                if (!string.IsNullOrWhiteSpace(s.Overview)) inner.Children.Add(Parts.Text(s.Overview, 26, Parts.Ink2, lineHeight: 38));
                if (report != null)
                {
                    foreach (var ep in report.Missing)
                    {
                        var episode = ep.Episode;
                        var still = Parts.Art(Parts.Remote(ep.Still), "#1A1E2A", null, 300, 169, 16, 400);
                        inner.Children.Add(Parts.RequestRow(
                            ("E" + ep.Episode + "  " + (ep.Name ?? "")).Trim(), ep.AirDate ?? "",
                            vm.EpisodeRequested(number, episode), vm.Busy == "S" + number + "E" + episode, true, vm.CanRequest, still,
                            (sender, e) => { var _ = vm.RequestEpisodeAsync(number, episode); }, null, "ep:" + number + ":" + episode, focus));
                    }
                }
                else if (vm.Report != null)
                {
                    // nothing aired yet: the season can be asked for ahead of time and is fetched when it airs
                    inner.Children.Add(Parts.Text(
                        string.IsNullOrWhiteSpace(s.AirDate) ? "Not out yet. Request it and it's fetched when it airs." : "Starts " + s.AirDate + ". Request it and it's fetched when it airs.",
                        26, Parts.Ink2));
                }
                else if (!vm.CanRequest)
                {
                    inner.Children.Add(Parts.Text("Episodes can be listed once requests are available for this profile.", 26, Parts.Ink2));
                }
                else
                {
                    inner.Children.Add(new Grid { Height = 96, Children = { new Spinner() } });
                }
                block.Children.Add(inner);
            }
            return Parts.Glass(block, 16);
        }

        // ---- what the buttons do ----

        async void OnTrailer()
        {
            var key = await vm.TrailerKeyAsync();
            if (key != null) ShellPage.Current.Go(RouteTable.Player, PlayerArgs.ForYouTube(key));
        }

        void OpenMore(TmdbMore m)
        {
            if (m.TitleId != null) ShellPage.Current.Go(RouteTable.Title, m.TitleId);
            else ShellPage.Current.Go(TitleRoutes.Tmdb, TitleRoutes.TmdbArg(m.MediaType, m.TmdbId));
        }
    }
}
