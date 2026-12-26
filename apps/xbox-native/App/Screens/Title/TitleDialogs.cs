using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Windows.UI.Text;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.Titles
{
    /// <summary>What "Report a problem" collected.</summary>
    internal sealed class ReportChoice
    {
        public string TargetId;
        public TitleIssueProblem Problem;
        public string Note;
    }

    /// <summary>The playlist picker's answer: an existing playlist, or the name of a new one.</summary>
    internal sealed class PlaylistChoice
    {
        public string PlaylistId;
        public string NewName;
    }

    /// <summary>
    /// The title page's pop-ups (TDialog on Android): More, Version, Add to playlist, Rate, Report a problem. Frosted
    /// sheets like <see cref="TDialog"/>, one at a time; B or Esc closes. Each returns what was picked, or null.
    /// </summary>
    internal static class TitleDialogs
    {
        static bool open;

        /// <summary>Shows a sheet; <paramref name="build"/> gets the callback that closes it with an answer.</summary>
        public static async Task<T> ChooseAsync<T>(string title, Func<Action<T>, UIElement> build) where T : class
        {
            if (open) return null;
            open = true;
            try
            {
                T result = null;
                var dialog = new ContentDialog
                {
                    Title = title,
                    CloseButtonText = "Cancel",
                    DefaultButton = ContentDialogButton.None,
                    Background = Ui.Brush(0xF5121319),
                    Foreground = Ui.Resource<Brush>("InkBrush"),
                    FontFamily = Ui.Resource<FontFamily>("GeistFont"),
                    CornerRadius = new CornerRadius(28),
                    CloseButtonStyle = Ui.Resource<Style>("TButtonStyle"),
                };
                dialog.Content = build(value => { result = value; dialog.Hide(); });
                dialog.Opened += (s, e) => Parts.FirstFocusable(dialog.Content as DependencyObject)?.Focus(FocusState.Programmatic);
                await dialog.ShowAsync();
                return result;
            }
            finally
            {
                open = false;
            }
        }

        static Button Row(string label, Action click, bool on = false)
        {
            var b = new Button
            {
                Style = Parts.Res("TButtonStyle"), Content = label, HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Left, Padding = new Thickness(32, 0, 32, 0),
            };
            if (on) b.Background = Ui.Resource<Brush>("AccentFaintBrush");
            b.Click += (s, e) => click();
            return b;
        }

        static TextBlock Label(string text) => Parts.Text(text, 24, Parts.Ink3, FontWeights.Medium);

        static UIElement Scroll(StackPanel list) => new ScrollViewer
        {
            Content = list, MaxHeight = 640, Width = 752, Padding = new Thickness(16), VerticalScrollBarVisibility = ScrollBarVisibility.Hidden,
            VerticalScrollMode = ScrollMode.Enabled, HorizontalScrollMode = ScrollMode.Disabled, IsTabStop = false,
        };

        /// <summary>The "More" menu. Returns the chosen key: version, shuffle, playlist, wrong:&lt;id&gt;|&lt;label&gt;, report; null when closed.</summary>
        public static Task<string> MoreAsync(TitleDetail d, TitleVersion chosen, IList<KeyValuePair<string, string>> targets, bool? disliked = null)
        {
            return ChooseAsync<string>("More", pick =>
            {
                var list = new StackPanel { Spacing = 16 };
                if (chosen != null) list.Children.Add(Row("Version: " + chosen.Label, () => pick("version")));
                if (d.Kind == "show") list.Children.Add(Row("Shuffle", () => pick("shuffle")));
                list.Children.Add(Row("Add to playlist", () => pick("playlist")));
                if (d.Playable || d.Next != null) list.Children.Add(Row("Test playback connection", () => pick("connection")));
                if (disliked != null) list.Children.Add(Row(disliked.Value ? "✓ Not for me (undo)" : "Not for me", () => pick("dislike"), disliked.Value));
                if (d.Playable || d.Next != null)
                {
                    var heading = Label("Wrong language");
                    heading.Margin = new Thickness(8, 12, 0, 0);
                    list.Children.Add(heading);
                    foreach (var t in targets)
                    {
                        var target = t;
                        list.Children.Add(Row(TitleLogic.Capitalise(t.Value), () => pick("wrong:" + target.Key + "|" + target.Value)));
                    }
                }
                list.Children.Add(Row("Report a problem", () => pick("report")));
                return Scroll(list);
            });
        }

        /// <summary>What can be done with one episode. Returns watched, love, rate or download; null when closed.</summary>
        public static Task<string> EpisodeAsync(string heading, bool watched, bool loved, int stars, string download)
        {
            return ChooseAsync<string>(heading, pick =>
            {
                var list = new StackPanel { Spacing = 16 };
                list.Children.Add(Row(watched ? "✓ Watched (undo)" : "Mark watched", () => pick("watched"), watched));
                list.Children.Add(Row(loved ? "♥ Loved (undo)" : "♡ Love this", () => pick("love"), loved));
                list.Children.Add(Row(stars > 0 ? "Your rating: " + new string('★', stars) : "☆ Rate", () => pick("rate"), stars > 0));
                list.Children.Add(Row(download, () => pick("download")));
                return Scroll(list);
            });
        }

        /// <summary>One of a short list (a filter, a sort). Returns the picked key; null when closed.</summary>
        public static Task<string> PickAsync(string title, IEnumerable<KeyValuePair<string, string>> options, string selected)
        {
            return ChooseAsync<string>(title, pick =>
            {
                var list = new StackPanel { Spacing = 16 };
                foreach (var o in options)
                {
                    var key = o.Key;
                    list.Children.Add(Row((key == selected ? "✓ " : "") + o.Value, () => pick(key), key == selected));
                }
                return Scroll(list);
            });
        }

        /// <summary>The versions of a movie or episode, grouped by edition. Returns the picked file id.</summary>
        public static Task<string> VersionAsync(IList<TitleVersion> versions, string selectedFileId)
        {
            return ChooseAsync<string>("Version", pick =>
            {
                var list = new StackPanel { Spacing = 16 };
                var groups = TitleLogic.GroupByEdition(versions);
                foreach (var g in groups)
                {
                    if (groups.Count > 1)
                    {
                        var h = Label(g.Name);
                        h.Margin = new Thickness(8, 12, 0, 0);
                        list.Children.Add(h);
                    }
                    foreach (var v in g.Versions)
                    {
                        var version = v;
                        list.Children.Add(Row(TitleLogic.VersionText(v) + (v.Preferred ? "  ·  default" : ""), () => pick(version.FileId), v.FileId == selectedFileId));
                    }
                }
                return Scroll(list);
            });
        }

        /// <summary>Rating an episode: five stars down to one, Clear. Returns 1-5, or 0 for Clear; null when closed.</summary>
        public static async Task<int?> RateAsync(string name, int current)
        {
            var answer = await ChooseAsync<string>("Rate " + name, pick =>
            {
                var list = new StackPanel { Spacing = 12, Width = 720 };
                for (var n = 5; n >= 1; n--)
                {
                    var stars = n;
                    list.Children.Add(Row(TitleLogic.StarText(n), () => pick(stars.ToString()), current == n));
                }
                if (current > 0) list.Children.Add(Row("Clear rating", () => pick("0")));
                return list;
            });
            return answer == null ? (int?)null : int.Parse(answer);
        }

        /// <summary>Add to playlist: the profile's playlists, or a new one by name.</summary>
        public static Task<PlaylistChoice> PlaylistAsync(IList<TitlePlaylist> playlists)
        {
            return ChooseAsync<PlaylistChoice>("Add to playlist", pick =>
            {
                var panel = new StackPanel { Spacing = 20, Width = 720 };
                var list = new StackPanel { Spacing = 12 };
                foreach (var p in playlists)
                {
                    var playlist = p;
                    list.Children.Add(Row(p.Name + "  ·  " + p.Count, () => pick(new PlaylistChoice { PlaylistId = playlist.Id })));
                }
                if (playlists.Count > 0) panel.Children.Add(new ScrollViewer { Content = list, MaxHeight = 440, VerticalScrollBarVisibility = ScrollBarVisibility.Hidden, IsTabStop = false });
                var name = new TextBox { PlaceholderText = "New playlist", FontSize = 28, MinHeight = 64, MaxLength = 80, AcceptsReturn = false };
                var create = new Button { Style = Parts.Res("PrimaryButtonStyle"), Content = "Create", IsEnabled = false, HorizontalAlignment = HorizontalAlignment.Left };
                name.TextChanged += (s, e) => create.IsEnabled = !string.IsNullOrWhiteSpace(name.Text);
                create.Click += (s, e) => pick(new PlaylistChoice { NewName = name.Text.Trim() });
                panel.Children.Add(name);
                panel.Children.Add(create);
                return panel;
            });
        }

        /// <summary>
        /// "Report a problem": what it is about (when there is a choice), then what is wrong; "Something else" asks for
        /// a few words. <paramref name="startTarget"/> is the target when there is only one.
        /// </summary>
        public static Task<ReportChoice> ReportAsync(IList<KeyValuePair<string, string>> targets, string startTarget, IList<TitleIssueProblem> problems)
        {
            return ChooseAsync<ReportChoice>("Report a problem", pick =>
            {
                var host = new ContentControl { Width = 720, HorizontalContentAlignment = HorizontalAlignment.Stretch };
                string target = startTarget ?? "";
                TitleIssueProblem other = null;

                void Show()
                {
                    var list = new StackPanel { Spacing = 12 };
                    if (target.Length == 0)
                    {
                        var h = Label("What is it about?");
                        h.Margin = new Thickness(8, 0, 0, 0);
                        list.Children.Add(h);
                        foreach (var t in targets)
                        {
                            var chosen = t.Key;
                            list.Children.Add(Row(TitleLogic.Capitalise(t.Value), () => { target = chosen; Show(); }));
                        }
                    }
                    else if (other != null)
                    {
                        var note = new TextBox { PlaceholderText = "Describe the problem", FontSize = 28, MinHeight = 64, MaxLength = 500, AcceptsReturn = false };
                        var send = new Button { Style = Parts.Res("PrimaryButtonStyle"), Content = "Send report", IsEnabled = false, HorizontalAlignment = HorizontalAlignment.Left };
                        note.TextChanged += (s, e) => send.IsEnabled = !string.IsNullOrWhiteSpace(note.Text);
                        send.Click += (s, e) => pick(new ReportChoice { TargetId = target, Problem = other, Note = note.Text.Trim() });
                        list.Children.Add(note);
                        list.Children.Add(send);
                    }
                    else if (problems.Count == 0)
                    {
                        list.Children.Add(Parts.Text("This server can't take reports from here yet.", 26, Parts.Ink2));
                    }
                    else
                    {
                        foreach (var group in problems.GroupBy(p => p.Heading))
                        {
                            var h = Label(group.Key);
                            h.Margin = new Thickness(8, 12, 0, 0);
                            list.Children.Add(h);
                            foreach (var p in group)
                            {
                                var problem = p;
                                list.Children.Add(Row(p.Label, () =>
                                {
                                    if (problem.Key == "other") { other = problem; Show(); }
                                    else pick(new ReportChoice { TargetId = target, Problem = problem });
                                }));
                            }
                        }
                    }
                    host.Content = Scroll(list);
                    var focus = Parts.FirstFocusable(host.Content as DependencyObject);
                    // after the new content is in place, put the cursor on its first choice
                    var ignored = host.Dispatcher.RunIdleAsync(a => (Parts.FirstFocusable(host) ?? focus)?.Focus(FocusState.Programmatic));
                }

                Show();
                return host;
            });
        }
    }
}
