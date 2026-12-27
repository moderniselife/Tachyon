using System;
using System.Collections.Generic;
using System.Linq;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Home;
using Tachyon.XboxNative.Player;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Tachyon.XboxNative.Titles;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.TuneScreens
{
    /// <summary>"Tune your recommendations" (the heart next to the profile picture; TuneScreen.kt).</summary>
    public sealed partial class TunePage : Page
    {
        static readonly (string, string)[] Answers = { ("love", "Love it"), ("like", "Like it"), ("dislike", "Not for me"), ("unseen", "Haven't seen it"), ("skip", "Skip") };

        readonly StackPanel root = new StackPanel { Spacing = 20, Padding = new Thickness(96, 152, 96, 64) };
        readonly StackPanel genresHost = new StackPanel { Spacing = 8 };
        readonly StackPanel cardHost = new StackPanel { Spacing = 16, MaxWidth = 960, HorizontalAlignment = HorizontalAlignment.Left };
        readonly TextBlock problem = Text("", 24);
        readonly List<TuneCard> queue = new List<TuneCard>();
        readonly HashSet<string> answered = new HashSet<string>();
        List<GenreOption> genres = new List<GenreOption>();
        GenrePicks picks;
        bool? noKids;
        bool loading;

        public TunePage()
        {
            root.Children.Add(Text("Tune your recommendations", 48));
            root.Children.Add(Text("Choose a genre to switch between love, avoid and neither.", 24));
            root.Children.Add(genresHost);
            root.Children.Add(problem);
            root.Children.Add(cardHost);
            Content = new ScrollViewer { Content = root };
        }

        static TextBlock Text(string text, double size) => new TextBlock { Text = text, FontSize = size, TextWrapping = TextWrapping.Wrap, Foreground = Parts.Ink };

        protected override async void OnNavigatedTo(NavigationEventArgs e)
        {
            queue.Clear();
            answered.Clear();
            problem.Text = "";
            More();
            try
            {
                var mine = (await AppSession.Api.TasteAsync()).Genres;
                // loved first, then avoided, then the rest
                genres = (await AppSession.Api.TasteGenresAsync()).OrderBy(g => mine.Love.Contains(g.Id) ? 0 : mine.Avoid.Contains(g.Id) ? 1 : 2).ToList();
                picks = mine;
                noKids = (await AppSession.Api.PreferencesAsync()).NoKids;
                ShowGenres(null);
            }
            catch (Exception)
            {
                problem.Text = "Couldn't load your genres. Check the connection and try again.";
            }
        }

        // rows of six, rebuilt on a change; focus goes back to the chip that was pressed
        void ShowGenres(string focused)
        {
            genresHost.Children.Clear();
            if (picks == null) return;
            var chips = genres.Select(g =>
            {
                var mark = picks.Love.Contains(g.Id) ? "♥ " : picks.Avoid.Contains(g.Id) ? "✕ " : "";
                var b = Parts.Secondary(mark + g.Name, (s, e) => Cycle(g.Id), g.Id);
                return b;
            }).ToList();
            if (noKids != null) chips.Add(Parts.Secondary("Hide kids' content: " + (noKids.Value ? "On" : "Off"), (s, e) => HideKids(), "nokids"));
            StackPanel line = null;
            for (var i = 0; i < chips.Count; i++)
            {
                if (i % 6 == 0) genresHost.Children.Add(line = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 });
                line.Children.Add(chips[i]);
            }
            var again = chips.FirstOrDefault(b => (string)b.Tag == focused);
            if (again != null) again.Loaded += (s, e) => again.Focus(FocusState.Programmatic);
        }

        async void Cycle(string id)
        {
            var before = picks;
            picks = TuneLogic.Cycle(before, id);
            problem.Text = "";
            ShowGenres(id);
            try { await AppSession.Api.SaveTasteAsync(new TasteUpdate { Genres = picks }); }
            catch (Exception)
            {
                picks = before;
                ShowGenres(id);
                problem.Text = "Couldn't save your genres. Try again.";
            }
        }

        async void HideKids()
        {
            var on = !noKids.Value;
            noKids = on;
            ShowGenres("nokids");
            try { await AppSession.Api.SetPreferencesAsync(noKids: on); }
            catch (Exception)
            {
                noKids = !on;
                ShowGenres("nokids");
                problem.Text = "Couldn't save that setting. Try again.";
            }
        }

        async void More()
        {
            if (loading) return;
            loading = true;
            if (queue.Count == 0) ShowCard();
            try
            {
                var had = queue.Count;
                TuneLogic.Merge(queue, await AppSession.Api.TuneNextAsync(), answered);
                loading = false;
                if (had == 0) ShowCard();
            }
            catch (Exception)
            {
                loading = false;
                problem.Text = "Couldn't load titles. Check the connection and try again.";
                if (queue.Count == 0)
                {
                    cardHost.Children.Clear();
                    cardHost.Children.Add(Parts.Secondary("Try again", (s, e) => { problem.Text = ""; More(); }));
                }
            }
        }

        void ShowCard()
        {
            cardHost.Children.Clear();
            var card = queue.FirstOrDefault();
            if (card == null)
            {
                cardHost.Children.Add(Text(loading ? "Finding titles…" : "That's all for now.", 28));
                return;
            }
            cardHost.Children.Add(new ArtBox { ImageUrl = HomeNav.Url(card.Art?.Backdrop, 1280), DecodeWidth = 1280, Width = 768, Height = 432, Bg = card.Art?.Bg, Title = "", HorizontalAlignment = HorizontalAlignment.Left });
            cardHost.Children.Add(Text(card.Title, 36));
            cardHost.Children.Add(Text(TuneLogic.Meta(card), 24));
            if (card.Overview != null) cardHost.Children.Add(Text(card.Overview, 24));
            if (card.TrailerKey != null)
                cardHost.Children.Add(Parts.Secondary("Watch trailer", (s, e) => ShellPage.Current.Go(RouteTable.Player, PlayerArgs.ForYouTube(card.TrailerKey))));
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
            Button first = null;
            foreach (var (rating, label) in Answers)
            {
                var b = Parts.Secondary(label, (s, e) => Answer(rating));
                first = first ?? b;
                row.Children.Add(b);
            }
            cardHost.Children.Add(row);
            first.Loaded += (s, e) => first.Focus(FocusState.Programmatic);
        }

        // the next card shows at once; the answer saves behind it
        async void Answer(string rating)
        {
            var card = queue.FirstOrDefault();
            if (card == null) return;
            answered.Add(card.Id);
            queue.RemoveAt(0);
            problem.Text = "";
            ShowCard();
            try
            {
                await AppSession.Api.RateTitleAsync(card.Id, rating);
                if (queue.Count <= TuneLogic.Low) More();
            }
            catch (Exception)
            {
                answered.Remove(card.Id);
                queue.Insert(0, card);
                problem.Text = "Couldn't save that answer. Try again.";
                ShowCard();
            }
        }
    }
}
