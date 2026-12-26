// "Stats for nerds": what is playing, how it is delivered and how it is going, refreshed every second.
// Opened from the player's Stats chip; B (Back) closes it. The Close button is outside the part that refreshes, so
// the gamepad's focus never moves while the numbers change.
// UNVERIFIED locally: UWP builds only in CI.
using System;
using System.Collections.Generic;
using System.Linq;
using Tachyon.Core.Playback;
using Tachyon.XboxNative.Player.Engine;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.Player.Controls
{
    public sealed class StatsPanel
    {
        readonly PlaybackEngine engine;
        readonly Grid columns = new Grid { ColumnSpacing = 36 };
        readonly DispatcherTimer timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
        readonly StackPanel body = new StackPanel { Spacing = 14 };
        PlayerSheet sheet;

        StatsPanel(PlaybackEngine engine)
        {
            this.engine = engine;
            columns.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            columns.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var close = Kit.Primary("Close");
            close.Click += (s, e) => { if (sheet != null) sheet.Close(); };
            body.Children.Add(close);
            body.Children.Add(columns);
            Refresh();
            timer.Tick += (s, e) => Refresh();
            timer.Start();
        }

        public static StatsPanel Show(PlaybackEngine engine, Action closed)
        {
            var p = new StatsPanel(engine);
            p.sheet = PlayerSheet.Show("Stats for nerds", p.body, 1180, null, () => { p.timer.Stop(); if (closed != null) closed(); });
            return p;
        }

        void Refresh()
        {
            var session = engine.Session;
            if (session == null) return;
            var chosen = engine.SubtitleChoices().FirstOrDefault(c => c.Selected && c.Text != null);
            var sections = PlayerStats.Sections(session, engine.StatsLive(chosen == null ? null : chosen.Label));
            columns.Children.Clear();
            var left = new StackPanel { Spacing = 10 };
            var right = new StackPanel { Spacing = 10 };
            for (var i = 0; i < sections.Count; i++) (i < 2 ? left : right).Children.Add(Section(sections[i]));
            Grid.SetColumn(right, 1);
            columns.Children.Add(left);
            columns.Children.Add(right);
        }

        static UIElement Section(StatSection sec)
        {
            var box = new StackPanel { Spacing = 2 };
            box.Children.Add(Kit.Text(sec.Title, 22, "AccentBrush", true));
            foreach (var row in sec.Rows)
            {
                var line = new Grid { ColumnSpacing = 12 };
                line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(190) });
                line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                line.Children.Add(Kit.Text(row.Key, 20, "Ink2Brush"));
                var value = Kit.Text(row.Value, 20);
                value.TextWrapping = TextWrapping.Wrap; value.TextTrimming = TextTrimming.None;
                Grid.SetColumn(value, 1);
                line.Children.Add(value);
                box.Children.Add(line);
            }
            return box;
        }
    }
}
