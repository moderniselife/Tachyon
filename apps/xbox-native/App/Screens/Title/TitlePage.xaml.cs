using Tachyon.XboxNative.Player;
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Linq;
using Tachyon.Core;
using Tachyon.Core.Design;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Core;
using Windows.UI.Text;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.Titles
{
    /// <summary>
    /// A film, show, season or episode of the library (TitleBody on Android TV, ported from TitleScreen.kt, Vms.kt TitleVm
    /// and Vms2.kt TitleActionsVm; Apple's TitleView.swift behaves the same). The artwork fills the screen, blurred,
    /// under a scrim; the poster overlaps the title; Play or Resume, Mark watched, My List, the heart, Not for me and
    /// More are in one row; a show has season chips and one row per episode, with the episodes the library is
    /// missing in their places and each missing season under "Not in your library". The route parameter is the title's id.
    /// The page is rebuilt from its view models whenever they change, keeping focus on the same control.
    /// </summary>
    public sealed partial class TitlePage : Page
    {
        readonly FocusMemory focus = new FocusMemory();
        readonly TitleBackdrop backdrop = new TitleBackdrop();
        readonly StackPanel column = new StackPanel { Spacing = 20 };
        TitleVm vm;
        TitleActionsVm actions;
        PropertyChangedEventHandler onVm, onActions;
        FrameworkElement poster;
        string posterFor;
        string pickedFile;
        bool renderQueued, rendered;

        public TitlePage()
        {
            InitializeComponent();
            BackdropHost.Children.Add(backdrop);
            column.Padding = new Thickness(Parts.Pad, 48, Parts.Pad, 240);
            column.Margin = new Thickness(0, 192, 0, 0);
            Sheet.Children.Add(column);
            Error.Retry += (s, e) =>
            {
                Error.Visibility = Visibility.Collapsed;
                Loading.Visibility = Visibility.Visible;
                var _ = vm.RefreshAsync();
            };
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            var id = e.Parameter as string;
            if (string.IsNullOrEmpty(id)) { ShowError("That title can't be opened."); return; }
            vm = new TitleVm(AppSession.Api, id);
            actions = new TitleActionsVm(AppSession.Api, id);
            onVm = (s, a) =>
            {
                if (a.PropertyName == nameof(TitleVm.Detail) && vm.Detail != null) actions.Sync(vm.Detail);
                QueueRender();
            };
            onActions = (s, a) => QueueRender();
            vm.PropertyChanged += onVm;
            actions.PropertyChanged += onActions;
            var load = vm.LoadAsync();
            var warm = actions.WarmAsync();
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            if (vm != null) vm.PropertyChanged -= onVm;
            if (actions != null) actions.PropertyChanged -= onActions;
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

        // ---- drawing ----

        void Render()
        {
            renderQueued = false;
            var d = vm?.Detail;
            if (d == null)
            {
                if (vm != null && vm.DetailError != null) ShowError(vm.DetailError);
                else Loading.Visibility = Visibility.Visible;
                return;
            }
            Loading.Visibility = Visibility.Collapsed;
            Error.Visibility = Visibility.Collapsed;
            Scroller.Visibility = Visibility.Visible;

            var key = focus.Current();
            focus.Clear();
            column.Children.Clear();
            BuildArt(d);

            column.Children.Add(BuildTitleRow(d));
            AddTags(d);
            if (!string.IsNullOrWhiteSpace(d.Facts.Tagline)) column.Children.Add(Parts.Text(d.Facts.Tagline, 30, Parts.Ink2, italic: true));
            if (!string.IsNullOrWhiteSpace(d.Overview) || (d.OverviewRich != null && d.OverviewRich.Count > 0))
            {
                var overview = RichView.Build(d.OverviewRich, d.Overview, 30, 44, maxBlocks: 3, maxLines: 4);
                overview.MaxWidth = 1280;
                overview.HorizontalAlignment = HorizontalAlignment.Left;
                column.Children.Add(overview);
            }
            if (d.ReadyCount != null && d.EpisodeCount != null && d.ReadyCount > 0)
                column.Children.Add(Parts.Text(d.ReadyCount + " ready to start instantly", 24, Parts.Accent));
            var line = !string.IsNullOrEmpty(vm.Notice) ? vm.Notice : actions.Message;
            if (!string.IsNullOrEmpty(line)) column.Children.Add(Parts.Text(line, 26, Parts.Accent));
            // no Play button: say why, rather than leave a page that looks broken
            if (!d.Playable || TitleLogic.PlayTarget(d) == null) column.Children.Add(Parts.Text(TitleLogic.NothingToPlay(d), 26, Parts.Ink2));
            column.Children.Add(BuildButtons(d));
            if (d.Seasons.Count > 0) column.Children.Add(BuildSeasonChips(d));
            AddEpisodes(d);
            AddNotInLibrary(d);
            var about = Parts.About(TitleLogic.FactRows(d.Facts), d.Facts.ImdbId);
            if (about != null) column.Children.Add(about);

            Sheet.UpdateLayout(); // focus can only move to controls that have been laid out
            if (!rendered) focus.RestoreOrFirst(null, "play");
            else if (key != null) { if (!focus.Restore(key, "play")) focus.RestoreOrFirst(null, "play"); }
            else if (Windows.UI.Xaml.Input.FocusManager.GetFocusedElement() == null) focus.RestoreOrFirst(null, "play");
            rendered = true;
        }

        void BuildArt(TitleDetail d)
        {
            var art = Parts.Library(d.Art.Backdrop ?? d.Art.Thumb ?? d.Art.Poster, 1280);
            backdrop.SetArt(art);
            // as dark as this art needs for white text to stay readable (the art's own colour stands in for sampling its pixels)
            if (Palette.TryParse(d.Art.Bg, out var argb)) backdrop.Scrim = ArtContrast.ScrimFor(ArtContrast.Luminance((int)(argb & 0xFFFFFFu)));
            if (posterFor == d.Id) return;
            if (poster != null) Sheet.Children.Remove(poster);
            poster = null;
            posterFor = d.Id;
            if (d.Art.Poster == null) return;
            poster = Parts.Art(Parts.Library(d.Art.Poster, 400), d.Art.Bg, d.Title, 240, 360, 28);
            poster.HorizontalAlignment = HorizontalAlignment.Left;
            poster.VerticalAlignment = VerticalAlignment.Top;
            poster.Margin = new Thickness(Parts.Pad, 80, 0, 0);
            Sheet.Children.Add(poster);
        }

        FrameworkElement BuildTitleRow(TitleDetail d)
        {
            var hasPoster = d.Art.Poster != null;
            var row = new Grid { MinHeight = hasPoster ? 224 : 0 };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(hasPoster ? 272 : 0) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var words = new StackPanel { Spacing = 16 };
            var badge = Parts.BadgePill(d.Badge);
            if (badge != null) words.Children.Add(badge);
            words.Children.Add(Parts.Text(d.Title, 88, Parts.Ink, FontWeights.Bold, 92, spacing: -20));
            var meta = TitleLogic.MetaLine(d);
            if (!string.IsNullOrWhiteSpace(meta)) words.Children.Add(Parts.Text(meta, 28, Parts.Ink2));
            var ratings = d.Ratings?.Line;
            if (!string.IsNullOrWhiteSpace(ratings)) words.Children.Add(Parts.Text("★ " + ratings, 26, Parts.Ink2, FontWeights.SemiBold));
            Grid.SetColumn(words, 1);
            row.Children.Add(words);
            return row;
        }

        void AddTags(TitleDetail d)
        {
            if (d.Tags.Count == 0) return;
            var tags = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
            foreach (var t in d.Tags.Take(8))
            {
                tags.Children.Add(new Border
                {
                    CornerRadius = new CornerRadius(12), Background = Ui.Resource<Windows.UI.Xaml.Media.Brush>("FillBrush"),
                    Padding = new Thickness(16, 8, 16, 8), Child = Parts.Text(t, 24, Parts.Ink3),
                });
            }
            column.Children.Add(tags);
        }

        FrameworkElement BuildButtons(TitleDetail d)
        {
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 20, Padding = new Thickness(8, 20, 8, 20) };
            var playTarget = TitleLogic.PlayTarget(d);
            var movieLike = TitleLogic.IsMovieLike(d);
            var watched = vm.WatchedOverride ?? TitleLogic.IsWatched(d);

            if (playTarget != null && d.Playable)
                row.Children.Add(focus.Track(Parts.Primary(TitleLogic.HeroLabel(d.Next, "Play"), "Play", (s, e) => Play(playTarget, movieLike ? TitleLogic.FileToSend(d.Versions, pickedFile) : null), "play")));

            // Done at once, with a tick and a line above ("Marked as watched"); pressing again undoes it.
            if (movieLike) row.Children.Add(focus.Track(Parts.Toggle(watched ? "✓ Watched" : "Mark watched", watched, (s, e) => { var _ = vm.ToggleWatchedAsync(d.Id, !watched); }, "watched")));
            else row.Children.Add(focus.Track(Parts.Toggle(watched ? "✓ All watched" : "Mark all watched", watched, (s, e) => { var _ = vm.ToggleWatchedAsync(d.Id, !watched); }, "watched")));
            if (d.Kind == "movie" || d.Kind == "show") row.Children.Add(focus.Track(Parts.Secondary("Watch trailer", (s, e) => OnTrailer(), "trailer")));

            var onList = actions.InWatchlist == true;
            row.Children.Add(focus.Track(Parts.IconToggle(onList ? "Check" : "Plus", onList ? "Remove from watchlist" : "Add to watchlist", onList, (s, e) => { var _ = actions.ToggleWatchlistAsync(); }, "list")));
            var loved = actions.Favorite == true;
            row.Children.Add(focus.Track(Parts.IconToggle(loved ? "HeartFilled" : "Heart", loved ? "Loved. Remove the heart" : "Love this", loved, (s, e) => { var _ = actions.ToggleFavoriteAsync(); }, "love")));
            // keep it on this device (a film; each episode has its own pill): the Download area owns the button
            if (movieLike)
            {
                var copy = TitleLogic.ResolveVersion(d.Versions, pickedFile);
                row.Children.Add(focus.Track(DownloadScreens.DownloadAction.Icon(d.Id, "download", d.RuntimeMs, copy?.Size, TitleLogic.FileToSend(d.Versions, pickedFile))));
            }
            row.Children.Add(focus.Track(Parts.IconButton("More", "More", (s, e) => OnMore(), "more")));
            return row;
        }

        FrameworkElement BuildSeasonChips(TitleDetail d)
        {
            var chips = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, Padding = new Thickness(Parts.Pad + 8, 24, Parts.Pad, 24) };
            foreach (var s in d.Seasons)
            {
                var season = s;
                var chip = new Windows.UI.Xaml.Controls.Primitives.ToggleButton
                {
                    Style = Parts.Res("ChipStyle"), Content = s.Title, Tag = "season:" + s.Id, IsChecked = vm.SelectedSeason?.Id == s.Id,
                };
                chip.Click += (sender, e) => { var _ = vm.SelectSeasonAsync(season); };
                chips.Children.Add(focus.Track(chip));
            }
            // bleeds to the screen's edges so the row scrolls under the margins, the first chip lining up with the buttons above
            return new ScrollViewer { Style = Parts.Res("RowScrollerStyle"), Content = chips, Margin = new Thickness(-Parts.Pad, 0, -Parts.Pad, 0) };
        }

        void AddEpisodes(TitleDetail d)
        {
            if (vm.EpisodesLoading)
            {
                if (d.Seasons.Count > 0 || d.Kind == "season")
                    column.Children.Add(new Grid { Height = 120, Children = { new Spinner() } });
                return;
            }
            if (vm.EpisodesError != null) { column.Children.Add(Parts.Text(vm.EpisodesError, 28, Parts.Ink2)); return; }

            var season = d.Seasons.FirstOrDefault(s => s.Id == vm.SelectedSeason?.Id);
            var seasonNumber = season?.Number;
            var list = new StackPanel { Spacing = 12 };
            foreach (var slot in TitleLogic.Slots(vm.Episodes, vm.GapsFor(seasonNumber)))
            {
                if (slot.Episode != null) list.Children.Add(EpisodeRow(slot.Episode));
                else if (slot.Gap != null && seasonNumber != null) list.Children.Add(MissingEpisodeRow(seasonNumber.Value, slot.Gap));
            }
            if (list.Children.Count > 0) column.Children.Add(list);
        }

        FrameworkElement EpisodeRow(TitleCard ep)
        {
            var thumb = new Grid { Width = 256, Height = 144 };
            thumb.Children.Add(new ArtBox
            {
                ImageUrl = Parts.Library(ep.Art.Thumb ?? ep.Art.Backdrop ?? ep.Art.Poster, 640), Bg = ep.Art.Bg, Title = ep.Code ?? ep.Title, TitleSize = 28, DecodeWidth = 640,
            });
            if (ep.Progress != null && ep.Progress > 0 && !ep.Watched)
                thumb.Children.Add(new TProgressBar { Value = ep.Progress.Value, VerticalAlignment = VerticalAlignment.Bottom });
            RoundedClip.Apply(thumb, 20);

            var words = new StackPanel { Spacing = 4, VerticalAlignment = VerticalAlignment.Center };
            words.Children.Add(Parts.Text(TitleLogic.EpisodeHeading(ep), 26, Parts.Ink, FontWeights.SemiBold, 34, 1));
            vm.Ratings.TryGetValue(ep.Id, out var rating);
            var sub = TitleLogic.EpisodeState(ep, vm.Loved.Contains(ep.Id), TitleLogic.StarsOf(vm.Ratings.ContainsKey(ep.Id) ? rating : (int?)null));
            if (sub.Length > 0) words.Children.Add(Parts.Text(sub, 22, Parts.Ink3, lineHeight: 32, maxLines: 1));
            if (!string.IsNullOrWhiteSpace(ep.Overview)) words.Children.Add(Parts.Text(ep.Overview, 22, Parts.Ink2, lineHeight: 30, maxLines: 2));

            var hit = new Grid { ColumnSpacing = 20 };
            hit.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            hit.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            hit.Children.Add(thumb);
            Grid.SetColumn(words, 1);
            hit.Children.Add(words);

            // One button per episode besides playing it: Watched, Love, Rate and Download are in its menu (also on the controller's
            // Menu button, or a right click, anywhere on the episode). Four pills under every episode made a wall of buttons.
            var card = new Grid { ColumnSpacing = 24 };
            card.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            card.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            card.Children.Add(focus.Track(Parts.CardButton(hit, (s, e) => Play(ep.Id, null), "ep:" + ep.Id, TitleLogic.EpisodeHeading(ep))));
            var more = focus.Track(Parts.IconButton("More", "More for " + (ep.Code ?? ep.Title), (s, e) => OnEpisodeMore(ep), "ep:" + ep.Id + ":more"));
            more.VerticalAlignment = VerticalAlignment.Center;
            more.Margin = new Thickness(0, 0, 12, 0);
            Grid.SetColumn(more, 1);
            card.Children.Add(more);
            Ui.OnMenu(card, () => OnEpisodeMore(ep));
            return Parts.Glass(card, 12);
        }

        FrameworkElement MissingEpisodeRow(int season, TitleMissingEpisode gap)
        {
            var still = Parts.Art(Parts.Remote(gap.Still), "#1A1E2A", null, 192, 108, 16, 400);
            still.Opacity = 0.45;
            var name = string.IsNullOrWhiteSpace(gap.Name) ? "Episode " + gap.Episode : gap.Name;
            var title = "S" + season.ToString("00") + " E" + gap.Episode.ToString("00") + " · " + name;
            var requested = vm.IsEpisodeRequested(season, gap.Episode);
            var busy = vm.RequestingEpisode != null && vm.RequestingEpisode.Season == season && vm.RequestingEpisode.Episode == gap.Episode;
            return Parts.RequestRow(title, "Not in your library", requested, busy, true, true, still,
                (s, e) => { var _ = vm.RequestEpisodeAsync(season, gap.Episode); }, null, "missing:" + season + ":" + gap.Episode, focus);
        }

        /// <summary>Seasons the library doesn't have: whole aired ones, and ones not out yet, each with a Request button.</summary>
        void AddNotInLibrary(TitleDetail d)
        {
            var absent = vm.AbsentSeasons();
            var coming = vm.ComingSeasons();
            if (absent.Count == 0 && coming.Count == 0) return;
            var panel = new StackPanel { Spacing = 16, Margin = new Thickness(0, 32, 0, 0) };
            panel.Children.Add(Parts.Heading("Not in your library"));
            foreach (var s in absent)
            {
                var number = s.Number;
                panel.Children.Add(Parts.RequestRow(
                    s.Name ?? "Season " + number, s.EpisodeCount + " episode" + (s.EpisodeCount == 1 ? "" : "s") + " out",
                    vm.IsSeasonRequested(number), vm.Requesting == number, false, true, null,
                    (sender, e) => { var _ = vm.RequestSeasonAsync(number); }, null, "absent:" + number, focus));
            }
            foreach (var s in coming)
            {
                var number = s.Number;
                string detail;
                if (!string.IsNullOrEmpty(s.AirDate)) detail = "Starts " + s.AirDate + ". Request it and it's fetched when it airs.";
                else if (s.Announced) detail = "No date yet. Request it and it's fetched when it airs.";
                else detail = "Not announced yet. Request it and it's fetched when it airs.";
                panel.Children.Add(Parts.RequestRow(
                    s.Name ?? "Season " + number, detail, vm.IsSeasonRequested(number), vm.Requesting == number, false, true, null,
                    (sender, e) => { var _ = vm.RequestSeasonAsync(number); }, null, "coming:" + number, focus));
            }
            if (vm.RequestError != null) panel.Children.Add(Parts.Text(vm.RequestError, 26, Parts.Ink2));
            column.Children.Add(panel);
        }

        // ---- what the buttons do ----

        void Play(string titleId, string fileId) =>
            ShellPage.Current.Go(RouteTable.Player, TitlePlayRequest.For(titleId, fileId).ToRouteParameter());

        async void OnEpisodeMore(TitleCard ep)
        {
            var loved = vm.Loved.Contains(ep.Id);
            vm.Ratings.TryGetValue(ep.Id, out var rating);
            var stars = TitleLogic.StarsOf(vm.Ratings.ContainsKey(ep.Id) ? rating : (int?)null);
            var choice = await TitleDialogs.EpisodeAsync(TitleLogic.EpisodeHeading(ep), ep.Watched, loved, stars, DownloadScreens.DownloadAction.Label(ep.Id));
            if (choice == "watched") await vm.ToggleWatchedAsync(ep.Id, !ep.Watched);
            else if (choice == "love") await vm.ToggleLoveAsync(ep.Id);
            else if (choice == "rate") OnRate(ep, stars);
            else if (choice == "download") await DownloadScreens.DownloadAction.PressAsync(ep.Id, ep.DurationMs, null, null);
        }

        async void OnRate(TitleCard ep, int current)
        {
            var answer = await TitleDialogs.RateAsync(ep.Code ?? ep.Title, current);
            if (answer == null) return;
            await vm.RateAsync(ep.Id, answer.Value == 0 ? (int?)null : answer.Value);
        }

        async void OnTrailer()
        {
            var key = await actions.TrailerKeyAsync();
            if (key != null) ShellPage.Current.Go(RouteTable.Player, PlayerArgs.ForYouTube(key));
        }

        async void OnMore()
        {
            var d = vm.Detail;
            if (d == null) return;
            var chosen = d.Versions.Count > 1 ? TitleLogic.ResolveVersion(d.Versions, pickedFile) : null;
            var targets = TitleLogic.Targets(d, vm.SelectedSeason?.Id);
            var choice = await TitleDialogs.MoreAsync(d, chosen, targets, TitleLogic.IsMovieLike(d) || d.Kind == "show" ? actions.Disliked == true : (bool?)null);
            if (choice == null) return;

            if (choice == "version")
            {
                var file = await TitleDialogs.VersionAsync(d.Versions, chosen?.FileId);
                if (file != null) { pickedFile = file; QueueRender(); }
            }
            else if (choice == "dislike") await actions.ToggleDislikeAsync();
            else if (choice == "connection")
            {
                // the episode that would play next for a show, the title itself otherwise
                var target = d.Next != null ? d.Next.Id : d.Id;
                Tachyon.XboxNative.Player.Controls.ConnectionPanel.Show(AppSession.Api, target, null);
            }
            else if (choice == "shuffle")
            {
                ShellPage.Current.Go(RouteTable.Player, TitlePlayRequest.ShuffleOf(d.Id).ToRouteParameter());
            }
            else if (choice == "playlist")
            {
                await actions.LoadPlaylistsAsync();
                actions.Message = null;
                var pick = await TitleDialogs.PlaylistAsync(actions.Playlists);
                if (pick == null) return;
                if (pick.PlaylistId != null) await actions.AddToPlaylistAsync(pick.PlaylistId);
                else if (!string.IsNullOrWhiteSpace(pick.NewName)) await actions.CreatePlaylistAsync(pick.NewName);
            }
            else if (choice.StartsWith("wrong:", StringComparison.Ordinal))
            {
                var rest = choice.Substring("wrong:".Length);
                var bar = rest.IndexOf('|');
                if (bar > 0) await actions.MarkWrongLanguageAsync(rest.Substring(0, bar), rest.Substring(bar + 1));
            }
            else if (choice == "report")
            {
                await actions.LoadProblemsAsync();
                var report = await TitleDialogs.ReportAsync(targets, targets.Count == 1 ? targets[0].Key : "", actions.Problems);
                if (report != null) await actions.ReportAsync(report.TargetId, report.Problem, report.Note);
            }
        }
    }
}
