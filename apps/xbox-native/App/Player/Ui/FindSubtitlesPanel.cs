// "Find subtitles": search OpenSubtitles for the title in one language and download a result into the player.
// Ported from apps/android .../ui/FindSubtitles.kt. UNVERIFIED locally: UWP builds only in CI.
using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.Core.Playback;
using Tachyon.Core.PlayerUi;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Controls.Primitives;

namespace Tachyon.XboxNative.Player.Controls
{
    public static class FindSubtitlesPanel
    {
        /// <summary>
        /// Opens the panel. <paramref name="download"/> gets the chosen result and returns null when it worked (the panel
        /// closes) or a plain sentence when it did not (shown in the panel).
        /// </summary>
        public static PlayerSheet Show(ApiClient api, string titleId, string defaultLanguage, Func<SubtitleHit, Task<string>> download, Action closed)
        {
            var lang = defaultLanguage;
            var body = new StackPanel { Spacing = 14 };
            var chips = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            var chipScroll = new ScrollViewer
            {
                HorizontalScrollBarVisibility = ScrollBarVisibility.Hidden,
                HorizontalScrollMode = ScrollMode.Auto,
                VerticalScrollMode = ScrollMode.Disabled,
                VerticalScrollBarVisibility = ScrollBarVisibility.Disabled,
                Content = chips,
                IsTabStop = false,
            };
            var status = Kit.Text("", 24, "Ink2Brush");
            status.TextWrapping = TextWrapping.Wrap;
            status.TextTrimming = TextTrimming.None;
            var results = new StackPanel { Spacing = 8 };
            body.Children.Add(chipScroll);
            body.Children.Add(status);
            body.Children.Add(results);

            CancellationTokenSource cts = null;
            var busy = false;
            ToggleButton firstChip = null;
            var toggles = new List<ToggleButton>();

            Action search = null;
            search = async () =>
            {
                if (cts != null) cts.Cancel();
                var mine = cts = new CancellationTokenSource();
                results.Children.Clear();
                status.Foreground = Kit.Brush("Ink2Brush");
                status.Text = "Searching…";
                try
                {
                    var hits = await api.SearchSubtitlesAsync(titleId, lang, mine.Token);
                    if (mine.IsCancellationRequested) return;
                    if (hits.Count == 0) { status.Text = "No " + SubtitleFinderLogic.LanguageName(lang) + " subtitles found for this title."; return; }
                    status.Text = "";
                    foreach (var hit in hits) results.Children.Add(HitButton(hit, async h =>
                    {
                        if (busy) return;
                        busy = true;
                        status.Foreground = Kit.Brush("AccentBrush");
                        status.Text = "Downloading…";
                        var error = await download(h);
                        busy = false;
                        if (error != null) { status.Foreground = Kit.Brush("LiveBrush"); status.Text = error; }
                    }));
                }
                catch (OperationCanceledException) { }
                catch (Exception e)
                {
                    if (mine.IsCancellationRequested) return;
                    status.Foreground = Kit.Brush("LiveBrush");
                    status.Text = SubtitleFinderLogic.ErrorMessage(e);
                }
            };

            foreach (var option in SubtitleFinderLogic.Options(lang))
            {
                var code = option.Key;
                var chip = new ToggleButton { Content = option.Value, Style = Kit.Style("ChipStyle"), IsChecked = code == lang };
                chip.FontSize = 24;
                chip.MinHeight = 56;
                chip.Click += (s, e) =>
                {
                    lang = code;
                    foreach (var t in toggles) t.IsChecked = ReferenceEquals(t, s);
                    search();
                };
                toggles.Add(chip);
                chips.Children.Add(chip);
                if (code == lang) firstChip = chip;
            }

            var sheet = PlayerSheet.Show("Find subtitles", body, 860, firstChip, () => { if (cts != null) cts.Cancel(); if (closed != null) closed(); });
            search();
            return sheet;
        }

        static Button HitButton(SubtitleHit hit, Action<SubtitleHit> pick)
        {
            var stack = new StackPanel { Spacing = 2, Margin = new Thickness(0, 10, 0, 12) };
            stack.Children.Add(Kit.Text(SubtitleFinderLogic.Title(hit), 26));
            stack.Children.Add(Kit.Text(SubtitleFinderLogic.Meta(hit), 22, "Ink2Brush"));
            var badges = SubtitleFinderLogic.Badges(hit);
            if (badges.Count > 0) stack.Children.Add(Kit.Text(string.Join("  ·  ", badges), 20, "AccentBrush", true));
            var b = Kit.Button(stack);
            b.HorizontalAlignment = HorizontalAlignment.Stretch;
            b.HorizontalContentAlignment = HorizontalAlignment.Left;
            b.Padding = new Thickness(28, 0, 28, 0);
            b.Click += (s, e) => pick(hit);
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(b, SubtitleFinderLogic.Title(hit) + ", " + SubtitleFinderLogic.Meta(hit));
            return b;
        }
    }
}
