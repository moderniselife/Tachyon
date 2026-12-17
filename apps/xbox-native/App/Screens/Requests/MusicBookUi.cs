using System;
using System.Collections.Generic;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.RequestScreens
{
    /// <summary>
    /// The Music and Books tabs of the Requests screen (musicRequestItems and bookRequestItems in Android's MusicRequestsUi.kt and
    /// BookRequestsUi.kt), built in code like the rest of the screen. Every row is a button, so the controller reaches all of it.
    /// </summary>
    internal static class MusicBookUi
    {
        // ---- shared pieces ----

        /// <summary>One line: a cover and text that open something, and the buttons beside it.</summary>
        public static FrameworkElement Line(string cover, string title, string meta, string status, string detail, bool tall, Action open, string key,
            RequestUi.FocusKeeper focus, params UIElement[] actions)
        {
            var text = new StackPanel { Spacing = 6, VerticalAlignment = VerticalAlignment.Center };
            text.Children.Add(new TextBlock
            {
                Text = title ?? "", Style = RequestUi.Res<Style>("BodyStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"),
                TextWrapping = TextWrapping.NoWrap, TextTrimming = TextTrimming.CharacterEllipsis,
            });
            if (!string.IsNullOrEmpty(meta)) text.Children.Add(new TextBlock { Text = meta, Style = RequestUi.Res<Style>("MetaStyle"), TextTrimming = TextTrimming.CharacterEllipsis });
            if (status != null) text.Children.Add(RequestUi.StatusDot(RqLogic.Tone(status), RqLogic.StatusLabel(status)));
            if (!string.IsNullOrWhiteSpace(detail))
                text.Children.Add(new TextBlock { Text = detail, Style = RequestUi.Res<Style>("MetaStyle"), MaxLines = 2, TextWrapping = TextWrapping.WrapWholeWords, TextTrimming = TextTrimming.CharacterEllipsis });

            var inner = new Grid { ColumnSpacing = 24 };
            inner.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            inner.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            inner.Children.Add(tall ? RequestUi.Thumb(cover, title, 72, 108, 200) : RequestUi.Thumb(cover, title, 96, 96, 200));
            Grid.SetColumn(text, 1);
            inner.Children.Add(text);

            var row = new Grid { ColumnSpacing = 16, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var hit = new Button { Style = RequestUi.Res<Style>("CardButtonStyle"), Content = inner, HorizontalAlignment = HorizontalAlignment.Stretch };
            if (open != null) hit.Click += (s, e) => open();
            else hit.IsTabStop = false; // nothing to open: the buttons beside it are the stops
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(hit, string.IsNullOrEmpty(meta) ? title : title + ", " + meta);
            row.Children.Add(hit);
            if (open != null) focus.Reg("hit:" + key, hit);

            var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12, VerticalAlignment = VerticalAlignment.Center };
            foreach (var a in actions) if (a != null) buttons.Children.Add(a);
            if (buttons.Children.Count > 0)
            {
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                Grid.SetColumn(buttons, 1);
                row.Children.Add(buttons);
            }
            return row;
        }

        static UIElement Reg(RequestUi.FocusKeeper focus, string key, Button b)
        {
            focus.Reg(key, b);
            return b;
        }

        static void Wait(StackPanel body, string text) => body.Children.Add(RequestUi.Note(text));

        static void Subhead(StackPanel body, string text, double top = 0)
        {
            var h = RequestUi.Heading(text);
            h.Margin = new Thickness(RequestUi.Gutter, top, RequestUi.Gutter, 0);
            body.Children.Add(h);
        }

        static UIElement Retry(string message, Action retry)
        {
            var view = new ErrorView { Message = message ?? "", Height = 240, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            view.Retry += (s, e) => retry();
            return view;
        }

        // ---- music ----

        public static void Music(MusicRequestsVm vm, StackPanel body, RequestUi.FocusKeeper focus, Action<string> openArtist, Action<string> openAlbum, Action<string> retry)
        {
            if (vm.Error != null) Wait(body, vm.Error);
            switch (vm.State)
            {
                case RequestSearchState.Loading: Wait(body, "Searching…"); break;
                case RequestSearchState.Failed: body.Children.Add(Retry(vm.SearchError, () => retry(null))); break;
                case RequestSearchState.Done:
                    var r = vm.Results;
                    if (r == null || (r.Artists.Count == 0 && r.Albums.Count == 0)) { Wait(body, "No matches."); break; }
                    if (r.Artists.Count > 0)
                    {
                        Subhead(body, "Artists");
                        foreach (var a in r.Artists) body.Children.Add(ArtistBlock(vm, a, focus, openArtist, openAlbum));
                    }
                    if (r.Albums.Count > 0)
                    {
                        Subhead(body, "Albums");
                        foreach (var al in r.Albums) body.Children.Add(AlbumLine(vm, al, focus, openAlbum));
                    }
                    break;
            }

            if (vm.Waiting.Count > 0)
            {
                Subhead(body, "Music waiting for approval", 16);
                foreach (var w in vm.Waiting) body.Children.Add(MusicRequestLine(vm, w, true, focus, "w-"));
            }
            Subhead(body, "Your music requests", 16);
            if (vm.Mine == null) Wait(body, vm.MineError ?? "Loading…");
            else
            {
                var own = RqLogic.Own(vm.Mine.Requests);
                if (own.Count == 0) Wait(body, "No music requested yet. FLAC is fetched when there is one, otherwise MP3 at 320 kbps.");
                else foreach (var m in own) body.Children.Add(MusicRequestLine(vm, m, vm.Mine.CanManage, focus, "m-"));
            }
        }

        static UIElement AskControl(string asked, string pendingKey, string key, string label, string busyLabel, Action ask, bool free, RequestUi.FocusKeeper focus, string focusKey)
        {
            if (asked != null) return RequestUi.StatusDot(RqLogic.Tone(asked), RqLogic.StatusLabel(asked));
            return Reg(focus, focusKey, RequestUi.Pill(pendingKey == key ? busyLabel : label, ask, true, free));
        }

        static FrameworkElement AlbumLine(MusicRequestsVm vm, RqMusicAlbum a, RequestUi.FocusKeeper focus, Action<string> openAlbum)
        {
            var key = MusicRequestsVm.Key("album", a.Mbid);
            UIElement action = a.InLibrary
                ? RequestUi.StatusDot("ready", "In your library")
                : AskControl(vm.AskedStatus("album", a.Mbid, a.Requested), vm.Pending, key, "Request album", "Requesting…", () => _ = vm.RequestAsync("album", a.Mbid), vm.Pending == null, focus, "ask:" + key);
            return Line(a.Cover, a.Title, RqLogic.AlbumMeta(a), null, null, false, () => openAlbum(a.Mbid), "al-" + a.Mbid, focus, action);
        }

        static FrameworkElement ArtistBlock(MusicRequestsVm vm, RqMusicArtist a, RequestUi.FocusKeeper focus, Action<string> openArtist, Action<string> openAlbum)
        {
            var key = MusicRequestsVm.Key("artist", a.Mbid);
            var asked = vm.AskedStatus("artist", a.Mbid, a.Requested);
            var shown = vm.Albums.TryGetValue(a.Mbid, out var state);
            var actions = new List<UIElement>();
            if (asked != null) actions.Add(RequestUi.StatusDot(RqLogic.Tone(asked), RqLogic.StatusLabel(asked)));
            else
            {
                actions.Add(Reg(focus, "ask:" + key, RequestUi.Pill(vm.Pending == key ? "Requesting…" : "Request every studio album", () => _ = vm.RequestAsync("artist", a.Mbid), true, vm.Pending == null)));
                actions.Add(Reg(focus, "watch:" + a.Mbid, RequestUi.Pill(vm.Watch ? "And new albums: on" : "And new albums: off", () => vm.Watch = !vm.Watch, vm.Watch)));
            }
            actions.Add(Reg(focus, "albums:" + a.Mbid, RequestUi.Pill(shown ? "Hide albums" : "Show albums", () => _ = vm.ToggleAlbumsAsync(a.Mbid), false)));

            var block = new StackPanel { Spacing = 12 };
            block.Children.Add(Line(null, a.Name, RqLogic.ArtistMeta(a), null, null, false, () => openArtist(a.Mbid), "ar-" + a.Mbid, focus, actions.ToArray()));
            if (shown)
            {
                if (state.Loading) block.Children.Add(RequestUi.Note("Looking up albums…", RequestUi.Gutter + 48));
                else if (state.Error != null) block.Children.Add(RequestUi.Note(state.Error, RequestUi.Gutter + 48));
                else if (state.Albums == null || state.Albums.Count == 0) block.Children.Add(RequestUi.Note("No studio albums listed.", RequestUi.Gutter + 48));
                else
                    foreach (var al in state.Albums)
                    {
                        var line = AlbumLine(vm, al, focus, openAlbum);
                        line.Margin = new Thickness(line.Margin.Left + 48, 0, line.Margin.Right, 0);
                        block.Children.Add(line);
                    }
            }
            return block;
        }

        static FrameworkElement MusicRequestLine(MusicRequestsVm vm, RqMusicRequest r, bool manage, RequestUi.FocusKeeper focus, string prefix)
        {
            var actions = new List<UIElement>();
            if (manage && r.Status == "pending")
            {
                actions.Add(Reg(focus, prefix + "ok:" + r.Id, RequestUi.Pill("Approve", () => _ = vm.ActAsync(r, "approve"))));
                actions.Add(Reg(focus, prefix + "no:" + r.Id, RequestUi.Pill("Decline", () => _ = vm.ActAsync(r, "decline"), false)));
            }
            if (r.Status != "available") actions.Add(Reg(focus, prefix + "rm:" + r.Id, RequestUi.Pill("Remove", () => _ = vm.ActAsync(r, "remove"), false)));
            return Line(r.Cover, r.Title, RqLogic.RequestMeta(r, manage), r.Status, r.Detail, false, null, prefix + r.Id, focus, actions.ToArray());
        }

        // ---- books ----

        public static void Books(BookRequestsVm vm, StackPanel body, RequestUi.FocusKeeper focus, Action<string> retry)
        {
            var kinds = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12, Margin = new Thickness(RequestUi.Gutter, 0, RequestUi.Gutter, 0) };
            kinds.Children.Add(Reg(focus, "kind:audiobook", RequestUi.Pill("Audiobooks", () => _ = vm.ChooseKindAsync("audiobook"), vm.Kind == "audiobook")));
            kinds.Children.Add(Reg(focus, "kind:ebook", RequestUi.Pill("E-books", () => _ = vm.ChooseKindAsync("ebook"), vm.Kind == "ebook")));
            body.Children.Add(kinds);

            if (vm.Error != null) Wait(body, vm.Error);
            switch (vm.State)
            {
                case RequestSearchState.Loading: Wait(body, "Searching…"); break;
                case RequestSearchState.Failed: body.Children.Add(Retry(vm.SearchError, () => retry(null))); break;
                case RequestSearchState.Done:
                    if (vm.Results == null || vm.Results.Books.Count == 0) { Wait(body, "No matches."); break; }
                    foreach (var b in vm.Results.Books) body.Children.Add(BookLine(vm, b, focus));
                    break;
            }

            if (vm.Waiting.Count > 0)
            {
                Subhead(body, "Books waiting for approval", 16);
                foreach (var w in vm.Waiting) body.Children.Add(BookRequestLine(vm, w, true, focus, "bw-"));
            }
            Subhead(body, "Your book requests", 16);
            if (vm.Mine == null) Wait(body, vm.MineError ?? "Loading…");
            else if (vm.Mine.Requests.Count == 0) Wait(body, "No books requested yet. Audiobooks come as M4B when there is one, e-books as EPUB.");
            else foreach (var r in vm.Mine.Requests) body.Children.Add(BookRequestLine(vm, r, vm.Mine.CanManage, focus, "bm-"));
        }

        static FrameworkElement BookLine(BookRequestsVm vm, RqBookHit b, RequestUi.FocusKeeper focus)
        {
            var key = vm.Key(b);
            var asked = vm.AskedStatus(b);
            UIElement action = b.InLibrary
                ? RequestUi.StatusDot("ready", "In your library")
                : asked != null
                    ? RequestUi.StatusDot(RqLogic.Tone(asked), RqLogic.StatusLabel(asked))
                    : Reg(focus, "ask:" + key, RequestUi.Pill(vm.ButtonLabel(b), () => _ = vm.RequestAsync(b), true, vm.Pending == null));
            return Line(b.Cover, b.Title, RqLogic.BookMeta(b.Author, b.Year), null, null, true, null, "b-" + b.Work, focus, action);
        }

        static FrameworkElement BookRequestLine(BookRequestsVm vm, RqBookRequest r, bool manage, RequestUi.FocusKeeper focus, string prefix)
        {
            var actions = new List<UIElement>();
            if (manage && r.Status == "pending")
            {
                actions.Add(Reg(focus, prefix + "ok:" + r.Id, RequestUi.Pill("Approve", () => _ = vm.ActAsync(r, "approve"))));
                actions.Add(Reg(focus, prefix + "no:" + r.Id, RequestUi.Pill("Decline", () => _ = vm.ActAsync(r, "decline"), false)));
            }
            if (r.Status != "available") actions.Add(Reg(focus, prefix + "rm:" + r.Id, RequestUi.Pill("Remove", () => _ = vm.ActAsync(r, "remove"), false)));
            return Line(r.Cover, r.Title, RqLogic.BookRequestMeta(r, manage), r.Status, r.Detail, true, null, prefix + r.Id, focus, actions.ToArray());
        }
    }
}
