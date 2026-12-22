using System;
using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LiveScreens;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.RecordingScreens
{
    /// <summary>
    /// Recordings (RecordingsTab in Android's LiveScreens.kt): what is scheduled, recording and recorded, then the series rules.
    /// A finished recording plays through the player route; Cancel and Delete ask first.
    /// </summary>
    public sealed partial class RecordingsPage : Page
    {
        readonly StackPanel body = new StackPanel { Spacing = 20, Padding = new Thickness(0, 24, 0, 120) };
        readonly StackPanel results = new StackPanel { Spacing = 14 };
        readonly RequestUi.FocusKeeper focus = new RequestUi.FocusKeeper();
        RecordingsVm vm;
        bool busy;

        public RecordingsPage()
        {
            NavigationCacheMode = NavigationCacheMode.Disabled;
            body.Children.Add(new TextBlock
            {
                Text = "Recordings", Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"),
                Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0),
            });
            body.Children.Add(results);
            Content = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle"), Content = body };
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            vm = new RecordingsVm(AppSession.Api);
            vm.PropertyChanged += OnVm;
            Render();
            _ = vm.StartAsync();
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            if (vm != null) vm.PropertyChanged -= OnVm;
        }

        void OnVm(object sender, PropertyChangedEventArgs e) => Render();

        static Brush Tone(string tone)
        {
            switch (tone)
            {
                case "live": return Ui.Brush(0xFFFF6B6B);
                case "warn": return RequestUi.Res<Brush>("WaitBrush");
                case "accent": return RequestUi.Res<Brush>("AccentBrush");
                default: return RequestUi.Res<Brush>("Ink2Brush");
            }
        }

        void Render()
        {
            var keep = focus.Current();
            results.Children.Clear();
            focus.Clear();
            if (vm.Recordings == null)
            {
                if (vm.Error != null)
                {
                    var view = new ErrorView { Message = vm.Error, Height = 200, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
                    view.Retry += (s, e) => { vm.StartAsync(); };
                    results.Children.Add(view);
                }
                else results.Children.Add(new Grid { Height = 160, Children = { new Spinner() } });
                return;
            }
            if (vm.Notice != null) results.Children.Add(RequestUi.Note(vm.Notice));
            if (vm.Recordings.Count == 0) results.Children.Add(RequestUi.Note(RecordingsLogic.Empty));
            foreach (var r in vm.Recordings) results.Children.Add(Row(r));

            if (vm.Rules.Count > 0)
            {
                var head = RequestUi.Heading("Series rules");
                head.Margin = new Thickness(RequestUi.Gutter, 20, RequestUi.Gutter, 0);
                results.Children.Add(head);
                foreach (var rule in vm.Rules) results.Children.Add(RuleRow(rule));
            }
            if (keep == null || !focus.Restore(keep)) focus.FocusFirst();
        }

        FrameworkElement Row(Recording r)
        {
            var s = LiveTime.Parse(r.Start);
            var text = new StackPanel { Spacing = 4, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(new TextBlock
            {
                Text = RecordingsLogic.TitleLine(r), Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"),
                TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis,
            });
            text.Children.Add(new TextBlock { Text = RecordingsLogic.WhenLine(r, s.HasValue ? LiveFormat.DayClock(s.Value) : ""), Style = RequestUi.Res<Style>("MetaStyle") });
            text.Children.Add(new TextBlock { Text = RecordingsLogic.StateLine(r), Style = RequestUi.Res<Style>("MetaStyle"), Foreground = Tone(RecordingsLogic.Tone(r)) });

            var hit = new Button { Style = RequestUi.Res<Style>("CardButtonStyle"), Content = text, HorizontalAlignment = HorizontalAlignment.Stretch };
            var canPlay = RecordingsLogic.CanPlay(r);
            var titleId = r.TitleId;
            // A recording that can't play still takes focus (so the D-pad can read it) and does nothing.
            if (canPlay) hit.Click += (a, b) => ShellPage.Current?.Go(RouteTable.Player, titleId);
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(hit, RecordingsLogic.TitleLine(r) + ", " + RecordingsLogic.StateLine(r));
            focus.Reg("rec-" + r.Id, hit);

            var action = RequestUi.Pill(RecordingsLogic.ActionLabel(r), () => OnRemove(r), false);
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(action, RecordingsLogic.ActionLabel(r) + " " + r.Title);
            focus.Reg("del-" + r.Id, action);
            return TwoColumn(hit, action);
        }

        FrameworkElement RuleRow(RecordingRule rule)
        {
            var text = new TextBlock
            {
                Text = RecordingsLogic.RuleLine(rule), Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"),
                VerticalAlignment = VerticalAlignment.Center, TextTrimming = TextTrimming.CharacterEllipsis,
            };
            var action = RequestUi.Pill("Remove", () => OnRemoveRule(rule), false);
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(action, "Remove rule " + RecordingsLogic.RuleLine(rule));
            focus.Reg("rule-" + rule.Id, action);
            return TwoColumn(text, action);
        }

        static FrameworkElement TwoColumn(FrameworkElement main, FrameworkElement action)
        {
            var row = new Grid { ColumnSpacing = 24, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.Children.Add(main);
            Grid.SetColumn(action, 1);
            row.Children.Add(action);
            return row;
        }

        async void OnRemove(Recording r)
        {
            if (busy) return;
            busy = true;
            try
            {
                var yes = await TDialog.ConfirmAsync(RecordingsLogic.ConfirmTitle(r), RecordingsLogic.ConfirmMessage(r), RecordingsLogic.ActionLabel(r), "Keep");
                if (yes) await vm.DeleteAsync(r);
            }
            finally { busy = false; }
        }

        async void OnRemoveRule(RecordingRule rule)
        {
            if (busy) return;
            busy = true;
            try
            {
                var yes = await TDialog.ConfirmAsync("Remove \"" + RecordingsLogic.RuleLine(rule) + "\"?", "It stops recording new showings. Recordings already made stay.", "Remove", "Keep");
                if (yes) await vm.DeleteRuleAsync(rule);
            }
            finally { busy = false; }
        }
    }
}
