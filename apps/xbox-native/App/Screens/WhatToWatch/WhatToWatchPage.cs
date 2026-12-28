using System;
using System.Collections.Generic;
using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Home;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.WhatToWatchScreens
{
    /// <summary>
    /// "Not sure what to watch?": Film or show, a mood, how much time, who is watching, then a big pick with the reason and
    /// "Something else", four more to say "More like this" or "Not this" to, and shelves (started and forgotten, comfort
    /// rewatches, hidden gems). B steps back one question. Built in code like New &amp; Hot; the logic is Core's
    /// <see cref="WhatToWatchVm"/>.
    /// </summary>
    public sealed partial class WhatToWatchPage : Page
    {
        const double Gutter = RequestUi.Gutter;

        readonly ScrollViewer scroll = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle") };
        readonly StackPanel body = new StackPanel { Spacing = 28, Padding = new Thickness(0, 24, 0, 120) };
        readonly RequestUi.FocusKeeper focus = new RequestUi.FocusKeeper();
        WhatToWatchVm vm;
        WhatStep shownStep = WhatStep.Kind;
        bool shownLoading = true;
        bool renderQueued;

        public WhatToWatchPage()
        {
            NavigationCacheMode = NavigationCacheMode.Enabled;
            scroll.Content = body;
            Content = scroll;
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            base.OnNavigatedTo(e);
            ShellPage.Current.BackHook = () => vm != null && vm.Back();
            if (vm != null) return; // coming back from a title: the answers and picks are as they were
            vm = new WhatToWatchVm(AppSession.Api);
            vm.PropertyChanged += OnVm;
            Render();
            _ = vm.StartAsync();
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            base.OnNavigatedFrom(e);
            if (ShellPage.Current != null) ShellPage.Current.BackHook = null;
        }

        void OnVm(object sender, PropertyChangedEventArgs e)
        {
            // several values change together; build the page once for them
            if (renderQueued) return;
            renderQueued = true;
            var idle = Dispatcher.RunAsync(Windows.UI.Core.CoreDispatcherPriority.Normal, () => { renderQueued = false; Render(); });
        }

        // ---- the page ----

        void Render()
        {
            var keep = focus.Current();
            focus.Clear();
            errorView = null;
            body.Children.Clear();
            var stepChanged = vm.Step != shownStep;
            var landed = vm.Step == WhatStep.Results && shownLoading && !vm.Loading;
            shownStep = vm.Step;
            shownLoading = vm.Loading;

            body.Children.Add(new TextBlock
            {
                Text = vm.Step == WhatStep.Results ? "Here's what to watch" : WhatToWatchLogic.StepTitle(vm.Step),
                Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"),
                Margin = new Thickness(Gutter, 0, Gutter, 0),
            });
            switch (vm.Step)
            {
                case WhatStep.Kind: BuildKind(); break;
                case WhatStep.Mood: BuildOptions(WhatStep.Mood, WhatToWatchLogic.Moods, 3); break;
                case WhatStep.Time: BuildOptions(WhatStep.Time, WhatToWatchLogic.Times(vm.Answers.Kind), 2); break;
                case WhatStep.Audience: BuildOptions(WhatStep.Audience, WhatToWatchLogic.Audiences, 1); break;
                default: BuildResults(); break;
            }

            var restored = !stepChanged && !landed && keep != null && focus.Restore(keep);
            if (!restored && (stepChanged || landed || keep != null || FocusManagerEmpty()))
            {
                var idle = Dispatcher.RunIdleAsync(a => { if (!(errorView?.FocusRetry() ?? false)) focus.FocusFirst(); });
            }
        }

        static bool FocusManagerEmpty() => !(Windows.UI.Xaml.Input.FocusManager.GetFocusedElement() is Control);

        ErrorView errorView;

        // ---- the questions ----

        Button Option(string key, WhatOption o, Action click)
        {
            var content = new StackPanel { Spacing = 2, HorizontalAlignment = HorizontalAlignment.Center };
            content.Children.Add(new TextBlock { Text = o.Label, FontSize = 30, TextWrapping = TextWrapping.WrapWholeWords, TextAlignment = TextAlignment.Center });
            if (!string.IsNullOrEmpty(o.Caption))
                content.Children.Add(new TextBlock { Text = o.Caption, Style = RequestUi.Res<Style>("MetaStyle"), TextAlignment = TextAlignment.Center });
            var b = new Button
            {
                Style = RequestUi.Res<Style>("TButtonStyle"), Content = content, HorizontalAlignment = HorizontalAlignment.Stretch, MinHeight = 96,
                HorizontalContentAlignment = HorizontalAlignment.Center,
            };
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(b, o.Label);
            b.Click += (s, e) => click();
            focus.Reg(key, b);
            return b;
        }

        void BuildOptions(WhatStep step, IReadOnlyList<WhatOption> options, int columns, bool withBack = true)
        {
            var grid = new Grid { Margin = new Thickness(Gutter, 0, Gutter, 0), ColumnSpacing = 20, RowSpacing = 20 };
            for (var c = 0; c < columns; c++) grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            for (var i = 0; i < options.Count; i++)
            {
                if (i % columns == 0) grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
                var value = options[i].Value;
                var b = Option("opt:" + step + ":" + i, options[i], () => vm.Choose(step, value));
                Grid.SetRow(b, i / columns);
                Grid.SetColumn(b, i % columns);
                grid.Children.Add(b);
            }
            body.Children.Add(grid);
            if (!withBack) return;
            var back = RequestUi.Pill("Back", () => vm.Back(), false);
            back.HorizontalAlignment = HorizontalAlignment.Left;
            back.Margin = new Thickness(Gutter, 0, 0, 0);
            focus.Reg("back", back);
            body.Children.Add(back);
        }

        void BuildKind()
        {
            BuildOptions(WhatStep.Kind, WhatToWatchLogic.Kinds, 3, false);
            var surprise = RequestUi.Pill("Surprise me", () => _ = vm.SurpriseAsync(), true);
            surprise.HorizontalAlignment = HorizontalAlignment.Left;
            surprise.Margin = new Thickness(Gutter, 0, 0, 0);
            focus.Reg("surprise", surprise);
            body.Children.Add(surprise);
            if (vm.First != null) AddShelves(vm.First.Shelves);
            else if (vm.Loading) body.Children.Add(new Grid { Height = 120, Children = { new Spinner() } });
        }

        // ---- the answer ----

        void BuildResults()
        {
            if (vm.Loading)
            {
                body.Children.Add(new Grid { Height = 360, Children = { new Spinner() } });
                AddNavButtons(false);
                return;
            }
            if (vm.Error != null)
            {
                errorView = new ErrorView { Message = vm.Error, Height = 260, Margin = new Thickness(Gutter, 0, Gutter, 0) };
                errorView.Retry += (s, e) => _ = vm.RetryAsync();
                body.Children.Add(errorView);
                AddNavButtons(false);
                return;
            }
            var big = vm.Big;
            if (big == null)
            {
                body.Children.Add(RequestUi.Note(WhatToWatchLogic.EmptyMessage));
                AddNavButtons(true);
                return;
            }
            var note = WhatToWatchLogic.LoosenedNote(vm.Data.Loosened);
            if (note != null) body.Children.Add(RequestUi.Note(note));
            body.Children.Add(BigPick(big));

            var posters = vm.Posters;
            if (posters.Count > 0)
            {
                body.Children.Add(RequestUi.Heading("Not quite right? Tell me more"));
                var stack = HomeBlocks.RowStack();
                foreach (var p in posters) stack.Children.Add(PosterWithChoices(p));
                body.Children.Add(HomeBlocks.Scroller(stack));
            }
            AddShelves(vm.Data.Shelves);
            AddNavButtons(false);
        }

        void AddNavButtons(bool startOverOnly)
        {
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, Margin = new Thickness(Gutter, 0, 0, 0) };
            var over = RequestUi.Pill("Start over", () => vm.StartOver(), startOverOnly);
            focus.Reg("over", over);
            row.Children.Add(over);
            if (!startOverOnly)
            {
                var back = RequestUi.Pill("Back", () => vm.Back(), false);
                focus.Reg("back", back);
                row.Children.Add(back);
            }
            body.Children.Add(row);
        }

        FrameworkElement BigPick(WhatPick p)
        {
            var grid = new Grid { Margin = new Thickness(Gutter, 0, Gutter, 0), ColumnSpacing = 48 };
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            var text = new StackPanel { Spacing = 14, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(new TextBlock
            {
                Text = p.Title, Style = RequestUi.Res<Style>("HeroTitleStyle"), FontSize = 64, LineHeight = 68, MaxLines = 2,
                TextWrapping = TextWrapping.WrapWholeWords, TextTrimming = TextTrimming.CharacterEllipsis, Foreground = RequestUi.Res<Brush>("InkBrush"),
            });
            var detail = WhatToWatchLogic.DetailLine(p);
            if (!string.IsNullOrWhiteSpace(detail)) text.Children.Add(new TextBlock { Text = detail, Style = RequestUi.Res<Style>("MetaStyle") });
            if (!string.IsNullOrWhiteSpace(p.Reason))
                text.Children.Add(new TextBlock { Text = p.Reason, Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), TextWrapping = TextWrapping.WrapWholeWords });
            if (!string.IsNullOrWhiteSpace(p.Overview))
                text.Children.Add(new TextBlock { Text = p.Overview, Style = RequestUi.Res<Style>("MetaStyle"), MaxLines = 3, TextWrapping = TextWrapping.WrapWholeWords, TextTrimming = TextTrimming.CharacterEllipsis });
            var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 16, Margin = new Thickness(0, 10, 0, 0) };
            var details = RequestUi.Pill("Details", () => HomeNav.OpenTitle(p.Id), true);
            var else_ = RequestUi.Pill("Something else", () => vm.SomethingElse(), false, vm.Count > 1);
            focus.Reg("details", details);
            focus.Reg("else", else_);
            buttons.Children.Add(details);
            buttons.Children.Add(else_);
            text.Children.Add(buttons);
            grid.Children.Add(text);

            var art = new ArtBox { ImageUrl = HomeNav.Thumb(p.Art, 960), Title = p.Title, TitleSize = 30, Bg = p.Art?.Bg, DecodeWidth = 960, Width = 640, Height = 360 };
            var frame = new Grid { Width = 640, Height = 360 };
            frame.Children.Add(art);
            RoundedClip.Apply(frame, 16);
            Grid.SetColumn(frame, 1);
            grid.Children.Add(frame);
            return grid;
        }

        FrameworkElement PosterWithChoices(WhatPick p)
        {
            var card = new PosterCard { Title = p.Title, Meta = WhatToWatchLogic.DetailLine(p), Bg = p.Art?.Bg, Badge = p.Badge, ImageUrl = HomeNav.Poster(p.Art) };
            card.Click += (s, e) => HomeNav.OpenTitle(p.Id);
            focus.Reg("poster:" + p.Id, card);
            var col = new StackPanel { Width = 224, Spacing = 10 };
            col.Children.Add(card);
            var like = Small("More like this", () => _ = vm.MoreLikeAsync(p.Id), "Like:" + p.Id);
            var not = Small("Not this", () => _ = vm.NotThisAsync(p.Id), "Not:" + p.Id);
            col.Children.Add(like);
            col.Children.Add(not);
            return col;
        }

        Button Small(string label, Action click, string key)
        {
            var b = RequestUi.Pill(label, click, false);
            b.HorizontalAlignment = HorizontalAlignment.Stretch;
            b.FontSize = 22;
            focus.Reg(key, b);
            return b;
        }

        // ---- shelves ----

        void AddShelves(List<DiscoverRow> shelves)
        {
            foreach (var row in shelves)
            {
                if (row.Items.Count == 0) continue;
                var section = new SectionRow { Title = row.Title };
                var cards = new StackPanel { Orientation = Orientation.Vertical };
                if (!string.IsNullOrWhiteSpace(row.Subtitle))
                    cards.Children.Add(new TextBlock
                    {
                        Text = row.Subtitle, FontSize = 24, Foreground = RequestUi.Res<Brush>("Ink2Brush"), Margin = new Thickness(Gutter, -6, Gutter, -8),
                    });
                var stack = HomeBlocks.RowStack();
                for (var i = 0; i < row.Items.Count; i++)
                {
                    var c = row.Items[i];
                    var card = new PosterCard { Title = c.Title, Meta = string.IsNullOrEmpty(c.Reason) ? c.Meta : c.Reason, Bg = c.Art?.Bg, Badge = c.Badge, Progress = c.Progress ?? 0, ImageUrl = HomeNav.Poster(c.Art) };
                    card.Click += (s, e) => HomeNav.OpenTitle(c.Id);
                    focus.Reg("shelf:" + row.Id + ":" + c.Id, card);
                    stack.Children.Add(card);
                }
                cards.Children.Add(HomeBlocks.Scroller(stack));
                section.Content = cards;
                body.Children.Add(section);
            }
        }
    }
}
