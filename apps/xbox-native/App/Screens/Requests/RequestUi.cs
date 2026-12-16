using System;
using System.Collections.Generic;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Input;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Shapes;

namespace Tachyon.XboxNative.RequestScreens
{
    /// <summary>The small pieces New &amp; Hot, Requests and My List are built from (all in code, from the design system's styles).</summary>
    internal static class RequestUi
    {
        public const double Gutter = 96;

        public static T Res<T>(string key) where T : class => Application.Current.Resources[key] as T;

        public static Brush ToneBrush(string tone)
        {
            switch (tone)
            {
                case "ready": return Res<Brush>("ReadyBrush");
                case "wait": return Res<Brush>("WaitBrush");
                case "accent": return Res<Brush>("AccentBrush");
                default: return Res<Brush>("Ink2Brush");
            }
        }

        /// <summary>A coloured dot and a few words ("Ready to watch").</summary>
        public static FrameworkElement StatusDot(string tone, string label)
        {
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 10, VerticalAlignment = VerticalAlignment.Center };
            row.Children.Add(new Ellipse { Width = 12, Height = 12, Fill = ToneBrush(tone), VerticalAlignment = VerticalAlignment.Center });
            row.Children.Add(new TextBlock
            {
                Text = label, Style = Res<Style>("MetaStyle"), Foreground = ToneBrush(tone),
                VerticalAlignment = VerticalAlignment.Center, TextTrimming = TextTrimming.CharacterEllipsis,
            });
            return row;
        }

        public static Button Pill(string label, Action click, bool primary = true, bool enabled = true)
        {
            var b = new Button
            {
                Style = Res<Style>(primary ? "PrimaryButtonStyle" : "TButtonStyle"),
                Content = label,
                IsEnabled = enabled,
                VerticalAlignment = VerticalAlignment.Center,
            };
            if (click != null) b.Click += (s, e) => click();
            return b;
        }

        public static TextBlock Heading(string text) => new TextBlock
        {
            Text = text, Style = Res<Style>("RowTitleStyle"), Foreground = Res<Brush>("InkBrush"), Margin = new Thickness(Gutter, 0, Gutter, 0),
        };

        public static TextBlock Note(string text, double left = Gutter) => new TextBlock
        {
            Text = text, Style = Res<Style>("MetaStyle"), TextWrapping = TextWrapping.WrapWholeWords, Margin = new Thickness(left, 0, Gutter, 0),
        };

        public static T Pad<T>(T el) where T : FrameworkElement
        {
            el.Margin = new Thickness(Gutter, 0, Gutter, 0);
            return el;
        }

        public static void OpenTmdb(string mediaType, long tmdbId) =>
            ShellPage.Current?.Go(SearchRoutes.Tmdb, SearchRoutes.TmdbArg(mediaType, tmdbId));

        public static void OpenTitle(string id) => Chips.OpenTitle(id);

        /// <summary>A picture's address: the server's get the sign-in token, a TMDB address is left as it is.</summary>
        public static string Img(string path, int width)
        {
            var session = AppSession.Store.Current;
            return ExternalArt.Url(session.ServerUrl, path, session.Token, width);
        }

        /// <summary>A small rounded picture (a request's poster, a playlist's still).</summary>
        public static FrameworkElement Thumb(string path, string title, double width, double height, int decode)
        {
            var host = new Grid { Width = width, Height = height };
            host.Children.Add(new ArtBox { ImageUrl = Img(path, decode), Title = title ?? "", TitleSize = 16, DecodeWidth = decode });
            RoundedClip.Apply(host, 10);
            return host;
        }

        /// <summary>
        /// One request: its poster, name and where it stands (RequestLine in Android's NewHot.kt). The poster and name open the
        /// title (here) or its page (not yet); a Play button sits beside it once it is ready.
        /// </summary>
        public static FrameworkElement RequestLine(MediaRequest r, Action<string> play, UIElement extra = null)
        {
            var state = RequestLogic.State(r.Status);
            var text = new StackPanel { Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(new TextBlock
            {
                Text = r.Title, Style = Res<Style>("BodyStyle"), Foreground = Res<Brush>("InkBrush"), TextWrapping = TextWrapping.NoWrap,
                TextTrimming = TextTrimming.CharacterEllipsis,
            });
            text.Children.Add(new TextBlock { Text = RequestLogic.Meta(r.Year, r.MediaType), Style = Res<Style>("MetaStyle") });
            text.Children.Add(StatusDot(state.Tone, state.Label));

            var inner = new Grid { ColumnSpacing = 24 };
            inner.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            inner.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var thumb = Thumb(r.Poster, r.Title, 72, 108, 200);
            inner.Children.Add(thumb);
            Grid.SetColumn(text, 1);
            inner.Children.Add(text);

            var hit = new Button { Style = Res<Style>("CardButtonStyle"), Content = inner, HorizontalAlignment = HorizontalAlignment.Stretch };
            hit.Click += (s, e) =>
            {
                if (r.TitleId != null) OpenTitle(r.TitleId);
                else OpenTmdb(r.MediaType, r.TmdbId);
            };
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(hit, r.Title + ", " + state.Label);

            var row = new Grid { ColumnSpacing = 24, Margin = new Thickness(Gutter, 0, Gutter, 0) };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.Children.Add(hit);
            UIElement action = extra;
            if (action == null && r.Status == "available" && r.TitleId != null)
            {
                var id = r.TitleId;
                action = Pill("Play", () => play(id));
            }
            if (action != null)
            {
                Grid.SetColumn((FrameworkElement)action, 1);
                row.Children.Add(action);
            }
            return row;
        }

        /// <summary>
        /// Keeps the D-pad where it was when a page rebuilds itself: controls are registered by key as they are built,
        /// and focus returns to the one that had it.
        /// </summary>
        public sealed class FocusKeeper
        {
            readonly Dictionary<string, Control> controls = new Dictionary<string, Control>();

            public void Clear() => controls.Clear();

            public void Reg(string key, Control c)
            {
                if (key != null && c != null) controls[key] = c;
            }

            /// <summary>The key of the registered control that has focus now, or null.</summary>
            public string Current()
            {
                var focused = FocusManager.GetFocusedElement();
                foreach (var kv in controls)
                    if (ReferenceEquals(kv.Value, focused)) return kv.Key;
                return null;
            }

            public bool Restore(string key)
            {
                return key != null && controls.TryGetValue(key, out var c) && c.Focus(FocusState.Programmatic);
            }

            public bool FocusFirst()
            {
                foreach (var c in controls.Values) return c.Focus(FocusState.Programmatic);
                return false;
            }
        }
    }
}
