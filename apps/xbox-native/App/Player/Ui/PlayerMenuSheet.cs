// The audio, subtitles, version, chapters and speed menus: a sheet with one big row per choice.
// UNVERIFIED locally: UWP builds only in CI.
using System;
using System.Collections.Generic;
using Tachyon.Core.PlayerUi;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.Player.Controls
{
    public static class PlayerMenuSheet
    {
        /// <summary>
        /// Shows rows. Choosing a row closes the menu and calls <paramref name="chosen"/>; a row with KeepOpen calls it
        /// and rebuilds the list (so a changed label, like the subtitle timing, shows) without closing.
        /// </summary>
        public static PlayerSheet Show(string title, Func<List<MenuRow>> rows, Action<MenuRow> chosen, Action closed = null, double width = 620)
        {
            var list = new StackPanel { Spacing = 8 };
            PlayerSheet sheet = null;
            Button first = null;

            Action<int> build = null;
            build = focusIndex =>
            {
                list.Children.Clear();
                first = null;
                Button toFocus = null;
                var data = rows();
                for (var i = 0; i < data.Count; i++)
                {
                    var row = data[i];
                    if (!string.IsNullOrEmpty(row.Section))
                    {
                        var head = Kit.Text(row.Section, 22, "Ink3Brush", true);
                        head.Margin = new Thickness(12, i == 0 ? 0 : 16, 0, 0);
                        list.Children.Add(head);
                    }
                    var button = Row(row);
                    var index = i;
                    var picked = row;
                    button.Click += (s, e) =>
                    {
                        if (picked.KeepOpen) { chosen(picked); build(index); return; }
                        if (sheet != null) sheet.Close();
                        chosen(picked);
                    };
                    list.Children.Add(button);
                    if (first == null) first = button;
                    if (focusIndex < 0 ? row.Selected && toFocus == null : index == focusIndex) toFocus = button;
                }
                var target = toFocus ?? first;
                if (target != null && sheet != null) target.Focus(FocusState.Programmatic);
            };
            build(-1);
            sheet = PlayerSheet.Show(title, list, width, first, closed);
            return sheet;
        }

        static Button Row(MenuRow row)
        {
            var grid = new Grid();
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var label = Kit.Text(row.Label, 26);
            label.VerticalAlignment = VerticalAlignment.Center;
            grid.Children.Add(label);
            if (row.Selected)
            {
                var on = Kit.Text("On", 22, "AccentBrush", true);
                on.VerticalAlignment = VerticalAlignment.Center;
                Grid.SetColumn(on, 1);
                grid.Children.Add(on);
            }
            var b = Kit.Button(grid);
            b.HorizontalAlignment = HorizontalAlignment.Stretch;
            b.HorizontalContentAlignment = HorizontalAlignment.Stretch;
            b.Padding = new Thickness(28, 0, 28, 0);
            b.MinHeight = 64;
            if (row.Selected) b.Background = Kit.Brush("AccentSoftBrush");
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(b, row.Label + (row.Selected ? ", on" : ""));
            return b;
        }
    }
}
