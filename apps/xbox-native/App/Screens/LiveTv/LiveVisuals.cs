using System;
using Tachyon.Core;
using Tachyon.Core.Design;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Services;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.LiveScreens
{
    /// <summary>
    /// The pieces the Networks tab and a network's page share: network colours, logo and picture addresses, and the red "how far through" line.
    /// </summary>
    internal static class LiveVisuals
    {
        public static T Res<T>(string key) where T : class => Application.Current.Resources[key] as T;

        /// <summary>The network's colour as 0xAARRGGBB; the viewer's accent when it has none.</summary>
        public static uint Colour(string hex) =>
            Palette.ParseOr(string.IsNullOrWhiteSpace(hex) ? Theme.Accent : hex, 0xFFA8B8FF);

        /// <summary>The network colour at <paramref name="percent"/> percent opacity.</summary>
        public static SolidColorBrush Tint(string hex, int percent) =>
            Ui.Brush(((uint)(255 * percent / 100) << 24) | (Colour(hex) & 0x00FFFFFFu));

        /// <summary>A network's logo address on the server (the lead channel's logo), or null.</summary>
        public static string NetworkLogo(string logo, string logoChannelId)
        {
            var s = AppSession.Store.Current;
            return Urls.Media(s.ServerUrl, LiveLogic.NetworkLogoPath(logo, logoChannelId), s.Token, 160);
        }

        /// <summary>The picture of a programme (an XMLTV icon, usually on another host), or null.</summary>
        public static string ProgrammeArt(Programme p)
        {
            if (p == null || string.IsNullOrWhiteSpace(p.Icon)) return null;
            var s = AppSession.Store.Current;
            return Urls.Media(s.ServerUrl, p.Icon, s.Token, 640);
        }

        /// <summary>The first letter of a name, for a logo that has not loaded or does not exist.</summary>
        public static string Initial(string name) =>
            string.IsNullOrWhiteSpace(name) ? "·" : name.Trim().Substring(0, 1).ToUpperInvariant();

        public static TextBlock Text(string text, string style, Brush ink, double? size = null, int lines = 1)
        {
            var t = new TextBlock { Text = text ?? "", Style = Res<Style>(style), Foreground = ink, TextTrimming = TextTrimming.CharacterEllipsis };
            if (lines == 1) t.TextWrapping = TextWrapping.NoWrap; else { t.TextWrapping = TextWrapping.Wrap; t.MaxLines = lines; }
            if (size.HasValue) t.FontSize = size.Value;
            return t;
        }

        /// <summary>The small red "LIVE" badge.</summary>
        public static Border LiveBadge() => new Border
        {
            Background = Res<Brush>("LiveBrush"),
            CornerRadius = new CornerRadius(8),
            Padding = new Thickness(12, 2, 12, 2),
            VerticalAlignment = VerticalAlignment.Center,
            Child = new TextBlock { Text = "LIVE", FontSize = 20, FontWeight = Windows.UI.Text.FontWeights.Bold, Foreground = Ui.Brush(0xFFFFFFFF) },
        };
    }

    /// <summary>A thin red line showing how far through a programme it is; <see cref="Update"/> moves it as the minutes pass.</summary>
    internal sealed class LiveBar : Grid
    {
        readonly ColumnDefinition done = new ColumnDefinition();
        readonly ColumnDefinition left = new ColumnDefinition();
        readonly Programme programme;

        public LiveBar(Programme p, long nowMs, double height = 6)
        {
            programme = p;
            Height = height;
            Background = LiveVisuals.Res<Brush>("TrackBrush");
            ColumnDefinitions.Add(done);
            ColumnDefinitions.Add(left);
            var fill = new Border { Background = LiveVisuals.Res<Brush>("LiveBrush") };
            Children.Add(fill);
            Update(nowMs);
        }

        public void Update(long nowMs)
        {
            var v = LiveTime.Progress(programme, nowMs);
            done.Width = new GridLength(v, GridUnitType.Star);
            left.Width = new GridLength(1 - v, GridUnitType.Star);
        }
    }
}
