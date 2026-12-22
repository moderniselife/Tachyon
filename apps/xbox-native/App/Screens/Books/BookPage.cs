using Tachyon.XboxNative.Player;
using System.ComponentModel;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Tachyon.XboxNative.LibraryScreens;
using Tachyon.XboxNative.RequestScreens;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.UI.Xaml.Navigation;

namespace Tachyon.XboxNative.BookScreens
{
    /// <summary>
    /// One book (BookScreen in Android's MediaScreens.kt): cover, title, author, series, facts, how far you are, and Read
    /// (ebooks and comics, in the web reader) or Listen / Resume listening (audiobooks). The parameter is the book id.
    /// </summary>
    public sealed partial class BookPage : Page
    {
        readonly ScrollViewer scroll = new ScrollViewer { Style = RequestUi.Res<Style>("PageScrollerStyle") };
        readonly StackPanel body = new StackPanel { Spacing = 24, Padding = new Thickness(RequestUi.Gutter, 32, RequestUi.Gutter, 120) };
        readonly Grid busy = new Grid { Height = 240 };
        readonly ErrorView problem = new ErrorView { Height = 300, Visibility = Visibility.Collapsed };
        BookVm vm;

        public BookPage()
        {
            NavigationCacheMode = NavigationCacheMode.Disabled;
            busy.Children.Add(new Spinner());
            body.Children.Add(busy);
            body.Children.Add(problem);
            scroll.Content = body;
            Content = scroll;
            problem.Retry += (s, e) => _ = vm?.StartAsync();
        }

        protected override void OnNavigatedTo(NavigationEventArgs e)
        {
            vm = new BookVm(AppSession.Api, e.Parameter as string);
            vm.PropertyChanged += OnVm;
            _ = vm.StartAsync();
        }

        protected override void OnNavigatedFrom(NavigationEventArgs e)
        {
            if (vm != null) vm.PropertyChanged -= OnVm;
        }

        void OnVm(object sender, PropertyChangedEventArgs e)
        {
            busy.Visibility = vm.Loading ? Visibility.Visible : Visibility.Collapsed;
            if (vm.Error != null) { problem.Message = vm.Error; problem.Visibility = Visibility.Visible; }
            else problem.Visibility = Visibility.Collapsed;
            if (e.PropertyName == nameof(BookVm.Book) && vm.Book != null) Build(vm.Book);
        }

        static TextBlock Line(string text, string style, string brush)
        {
            return new TextBlock
            {
                Text = text, Style = RequestUi.Res<Style>(style), Foreground = RequestUi.Res<Brush>(brush), TextWrapping = TextWrapping.WrapWholeWords,
            };
        }

        void Build(BookDetail b)
        {
            while (body.Children.Count > 2) body.Children.RemoveAt(2);
            var cover = new Grid { Width = 240, Height = 360, VerticalAlignment = VerticalAlignment.Top };
            cover.Children.Add(new ArtBox { ImageUrl = CardItem.Media(b.Art?.Poster ?? b.Art?.Thumb, 480), Bg = b.Art?.Bg, Title = b.Title, TitleSize = 24, DecodeWidth = 480 });
            RoundedClip.Apply(cover, 14);

            var text = new StackPanel { Spacing = 10, MaxWidth = 1100 };
            text.Children.Add(new TextBlock { Text = b.Title, Style = RequestUi.Res<Style>("PageTitleStyle"), Foreground = RequestUi.Res<Brush>("InkBrush"), TextWrapping = TextWrapping.WrapWholeWords });
            if (!string.IsNullOrWhiteSpace(b.Author)) text.Children.Add(Line(b.Author, "BodyStyle", "AccentBrush"));
            var series = BookLogic.SeriesLine(b);
            if (series != null) text.Children.Add(Line(series, "MetaStyle", "Ink2Brush"));
            var facts = BookLogic.FactsLine(b);
            if (facts.Length > 0) text.Children.Add(Line(facts, "MetaStyle", "Ink2Brush"));
            var progress = BookLogic.ProgressLine(b);
            if (progress != null) text.Children.Add(Line(progress, "MetaStyle", "Ink2Brush"));
            var chapters = BookLogic.ChaptersLine(b);
            if (chapters != null) text.Children.Add(Line(chapters, "MetaStyle", "Ink2Brush"));

            Button main;
            if (BookLogic.IsAudio(b.Kind))
            {
                var resumed = BookLogic.ResumeMs(b) > 0;
                main = RequestUi.Pill(resumed ? "Resume listening" : "Listen", () => ShellPage.Current.Go(RouteTable.Player, PlayerArgs.ForBook(b.Id)));
            }
            else main = RequestUi.Pill("Read", () => ShellPage.Current.Go(RouteTable.BookReader, b.Id));
            main.HorizontalAlignment = HorizontalAlignment.Left;
            main.Margin = new Thickness(0, 12, 0, 0);
            text.Children.Add(main);

            var top = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 40 };
            top.Children.Add(cover);
            top.Children.Add(text);
            body.Children.Add(top);
            if (!string.IsNullOrWhiteSpace(b.Description) || (b.DescriptionRich != null && b.DescriptionRich.Count > 0))
            {
                var about = Titles.RichView.Build(b.DescriptionRich, b.Description, 28, 40);
                about.MaxWidth = 1300;
                body.Children.Add(about);
            }
            var idle = Dispatcher.RunIdleAsync(a => main.Focus(FocusState.Programmatic));
        }
    }
}
