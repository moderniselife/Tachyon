using System.Linq;
using System.Net;
using System.Threading.Tasks;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class BooksTests
    {
        const string Grid = @"{""items"":[
            {""id"":""b1"",""kind"":""ebook"",""title"":""Dune"",""author"":""Frank Herbert"",""format"":""epub"",""art"":{""poster"":""/api/v1/art/b1/poster""},""progress"":0.4},
            {""id"":""b2"",""kind"":""audiobook"",""title"":""Emma"",""meta"":""11 h"",""progress"":0.9,""finished"":true}],""nextCursor"":null}";

        const string Audio = @"{""id"":""b2"",""kind"":""audiobook"",""title"":""Emma"",""author"":""Jane Austen"",""format"":""m4b"",""year"":1815,""durationMs"":39900000,
            ""series"":""Classics"",""seriesIndex"":3.0,
            ""chapters"":[{""index"":0,""title"":""One"",""startMs"":0},{""index"":1,""title"":""Two"",""startMs"":600000}],
            ""parts"":[{""index"":1,""title"":""Part 2"",""durationMs"":1000000,""startMs"":1000000,""url"":""/api/v1/books/b2/audio/1""},
                       {""index"":0,""title"":""Part 1"",""durationMs"":1000000,""startMs"":0,""url"":""/api/v1/books/b2/audio/0""}],
            ""resume"":{""position"":""1500000"",""percent"":0.0375}}";

        [Fact]
        public async Task The_grid_sends_the_library_and_the_kind_chip_and_shows_authors_under_the_covers()
        {
            var h = new PathStub().On("GET", "/books", Grid);
            var page = await h.Api().BooksAsync("lib1", BookLogic.KindQuery("audiobook"), null);
            var q = h.To("GET", "/books").Single().Uri.Query;
            Assert.Contains("library=lib1", q);
            Assert.Contains("kind=audiobook", q);
            Assert.Contains("limit=100", q);
            var cards = BookLogic.AsCards(page);
            Assert.Equal("Frank Herbert", cards.Items[0].Meta);
            Assert.Equal(0.4, cards.Items[0].Progress);
            Assert.Equal("11 h", cards.Items[1].Meta);          // no author: the server's own line
            Assert.Null(cards.Items[1].Progress);               // finished books show no progress line
            Assert.Equal("/api/v1/art/b1/poster", cards.Items[0].Art.Poster);
        }

        [Fact]
        public void The_all_chip_asks_for_every_kind()
        {
            Assert.Null(BookLogic.KindQuery("all"));
            Assert.Null(BookLogic.KindQuery(null));
            Assert.Equal("comic", BookLogic.KindQuery("comic"));
        }

        [Fact]
        public async Task Each_chip_gets_its_own_list()
        {
            var h = new PathStub().On("GET", "/books", Grid);
            var vm = new BooksVm(h.Api(), "lib1");
            var first = vm.List;
            await first.StartAsync();
            Assert.Equal(2, first.Items.Count);
            var next = vm.Choose("ebook");
            Assert.NotSame(next, first);
            Assert.Empty(next.Items);
            await next.StartAsync();
            Assert.Contains("kind=ebook", h.To("GET", "/books").Last().Uri.Query);
        }

        [Fact]
        public async Task A_book_page_loads_and_a_missing_book_says_so()
        {
            var h = new PathStub().On("GET", "/books/b2", Audio).On("GET", "/books/gone", s => (HttpStatusCode.NotFound, @"{""error"":{""code"":""not_found"",""message"":""No such book.""}}"));
            var vm = new BookVm(h.Api(), "b2");
            await vm.StartAsync();
            Assert.Equal("Emma", vm.Book.Title);
            Assert.Null(vm.Error);
            var bad = new BookVm(h.Api(), "gone");
            await bad.StartAsync();
            Assert.Equal("No such book.", bad.Error);
            Assert.Null(bad.Book);
        }

        [Fact]
        public void The_page_words_are_plain()
        {
            var b = TachyonJson.Deserialize<BookDetail>(Audio);
            Assert.Equal("Classics #3", BookLogic.SeriesLine(b));
            Assert.Equal("M4B · 1815 · 11 h 5 min", BookLogic.FactsLine(b));
            Assert.Equal("2 chapters", BookLogic.ChaptersLine(b));
            b.Series = "S"; b.SeriesIndex = 2.5;
            Assert.Equal("S #2.5", BookLogic.SeriesLine(b));
            b.Finished = true;
            Assert.Equal("Finished", BookLogic.ProgressLine(b));
            b.Finished = false; b.Progress = 0.376;
            Assert.Equal("37% complete", BookLogic.ProgressLine(b));
            Assert.Null(BookLogic.Runtime(null));
            Assert.Equal("42 min", BookLogic.Runtime(42 * 60000));
            Assert.Equal("2 h", BookLogic.Runtime(2 * 3600000));
        }

        [Fact]
        public void Parts_play_in_order_and_a_place_in_the_book_is_found_in_them()
        {
            var b = TachyonJson.Deserialize<BookDetail>(Audio);
            var parts = BookLogic.Parts(b);
            Assert.Equal(new[] { "Part 1", "Part 2" }, parts.Select(p => p.Title).ToArray());
            BookLogic.Locate(parts, 1500000, out var i, out var off);
            Assert.Equal(1, i);
            Assert.Equal(500000, off);
            Assert.Equal(1500000, BookLogic.Global(parts, i, off));
            BookLogic.Locate(parts, 99000000, out i, out off);
            Assert.Equal(1, i);
            Assert.Equal(1000000, off);   // never past the end of the part
            Assert.Equal(1500000, BookLogic.ResumeMs(b));
            Assert.Equal("Two", BookLogic.ChapterAt(b.Chapters, 700000).Title);
            Assert.Equal("One", BookLogic.ChapterAt(b.Chapters, 0).Title);
            Assert.Null(BookLogic.ChapterAt(new System.Collections.Generic.List<BookChapter>(), 5));
        }

        [Fact]
        public void A_single_file_is_one_part_and_an_ebook_place_is_not_a_time()
        {
            var one = new BookDetail { Id = "x", Title = "T", FileUrl = "/f", DurationMs = 5000 };
            var parts = BookLogic.Parts(one);
            Assert.Single(parts);
            Assert.Equal("audio/mp4", parts[0].Mime);
            Assert.Empty(BookLogic.Parts(new BookDetail()));
            one.Resume = new BookResume { Position = "epubcfi(/6/4)" };
            Assert.Equal(0, BookLogic.ResumeMs(one));
            one.Resume = new BookResume { Position = "9000", Finished = true };
            Assert.Equal(0, BookLogic.ResumeMs(one));
        }

        [Fact]
        public void The_place_is_saved_every_fifteen_seconds_while_playing()
        {
            Assert.False(BookLogic.SaveDue(14999, 0, true));
            Assert.True(BookLogic.SaveDue(15000, 0, true));
            Assert.False(BookLogic.SaveDue(60000, 0, false));
            Assert.Equal(0.5, BookLogic.Percent(50, 100));
            Assert.Equal(1.0, BookLogic.Percent(500, 100));
            Assert.Equal(0.0, BookLogic.Percent(5, null));
        }

        [Fact]
        public void The_reader_address_keeps_the_session_in_the_fragment()
        {
            Assert.Equal("http://srv:8790/read/b 1".Replace(" ", "%20") + "#handoff=a%2Fb&profile=p2", BookLogic.ReaderUrl("http://srv:8790/", "b 1", "a/b", "p2"));
            Assert.Equal("http://srv:8790/read/b1", BookLogic.ReaderUrl("http://srv:8790", "b1", null, "p2"));
            Assert.DoesNotContain("?", BookLogic.ReaderUrl("http://srv:8790", "b1", "t", "p"));
        }

        [Fact]
        public async Task Progress_is_saved_as_text_milliseconds()
        {
            var h = new PathStub().On("PUT", "/books/b2/progress", "{}");
            await h.Api().SaveBookProgressAsync("b2", 1500000, 0.0375);
            var sent = h.To("PUT", "/books/b2/progress").Single();
            var body = Newtonsoft.Json.Linq.JObject.Parse(sent.Body);
            Assert.Equal("1500000", (string)body["position"]);
            Assert.Equal(0.0375, (double)body["percent"]);
            Assert.Null(body["finished"]);
        }

        static BookDetail TwoPartBook(bool chapters)
        {
            var b = new BookDetail
            {
                Id = "b2", Kind = "audiobook", Title = "Emma", Author = "Jane Austen", DurationMs = 3000000,
                Parts =
                {
                    new BookPart { Index = 0, DurationMs = 1000000, StartMs = 0, Url = "/p0" },
                    new BookPart { Index = 1, DurationMs = 2000000, StartMs = 1000000, Url = "/p1" },
                },
            };
            if (chapters)
            {
                b.Chapters.Add(new BookChapter { Index = 1, Title = "Two", StartMs = 500000 });
                b.Chapters.Add(new BookChapter { Index = 0, Title = "One", StartMs = 0 });
                b.Chapters.Add(new BookChapter { Index = 2, Title = "", StartMs = 2000000 });
            }
            return b;
        }

        [Fact]
        public void The_player_sees_a_book_as_a_title_with_the_author_under_it_and_its_chapters_in_order()
        {
            var b = TwoPartBook(true);
            var parts = BookLogic.Parts(b);
            var total = Tachyon.Core.PlayerUi.PlayerSources.BookTotal(b, parts);
            Assert.Equal(3000000, total);
            var item = Tachyon.Core.PlayerUi.PlayerSources.BookItem(b, total);
            Assert.Equal("audiobook", item.Kind);
            Assert.Equal("Emma", Tachyon.Core.PlayerUi.PlayerHeading.Heading(item));
            var chapters = Tachyon.Core.PlayerUi.PlayerSources.BookChapters(b, total);
            Assert.Equal(new long[] { 0, 500000, 2000000 }, chapters.Select(c => c.StartMs));
            Assert.Equal(new long[] { 500000, 2000000, 3000000 }, chapters.Select(c => c.EndMs));
            Assert.Equal("One", Tachyon.Core.PlayerUi.PlayerSources.Subheading(item, chapters, 100));
            Assert.Equal("Two", Tachyon.Core.PlayerUi.PlayerSources.Subheading(item, chapters, 600000));
            Assert.Equal("Jane Austen", Tachyon.Core.PlayerUi.PlayerSources.Subheading(item, chapters, 2500000));   // a chapter with no name
            Assert.Equal("Jane Austen", Tachyon.Core.PlayerUi.PlayerSources.Subheading(item, new System.Collections.Generic.List<Tachyon.Core.Playback.Chapter>(), 5));
            Assert.Equal(1000000 + 2000000, Tachyon.Core.PlayerUi.PlayerSources.BookTotal(new BookDetail(), parts));
        }

        [Fact]
        public void Next_and_previous_chapter_go_where_the_audiobook_page_took_them()
        {
            var b = TwoPartBook(true);
            var parts = BookLogic.Parts(b);
            Assert.Equal(500000, Tachyon.Core.PlayerUi.PlayerSources.ChapterTarget(parts, b.Chapters, 100000, 1));
            Assert.Null(Tachyon.Core.PlayerUi.PlayerSources.ChapterTarget(parts, b.Chapters, 2500000, 1));   // the last chapter
            Assert.Equal(500000, Tachyon.Core.PlayerUi.PlayerSources.ChapterTarget(parts, b.Chapters, 900000, -1));   // more than 3 s in: start of this one
            Assert.Equal(0, Tachyon.Core.PlayerUi.PlayerSources.ChapterTarget(parts, b.Chapters, 501000, -1));   // just in: the one before
            Assert.Equal(0, Tachyon.Core.PlayerUi.PlayerSources.ChapterTarget(parts, b.Chapters, 1000, -1));
        }

        [Fact]
        public void With_no_chapters_the_audio_files_are_the_chapters()
        {
            var b = TwoPartBook(false);
            var parts = BookLogic.Parts(b);
            Assert.Equal(1000000, Tachyon.Core.PlayerUi.PlayerSources.ChapterTarget(parts, b.Chapters, 10, 1));
            Assert.Null(Tachyon.Core.PlayerUi.PlayerSources.ChapterTarget(parts, b.Chapters, 1500000, 1));
            Assert.Equal(1000000, Tachyon.Core.PlayerUi.PlayerSources.ChapterTarget(parts, b.Chapters, 1500000, -1));   // more than 3 s into the second file
            Assert.Equal(0, Tachyon.Core.PlayerUi.PlayerSources.ChapterTarget(parts, b.Chapters, 1001000, -1));
            Assert.Equal(0, Tachyon.Core.PlayerUi.PlayerSources.ChapterTarget(parts, b.Chapters, 500, -1));
            Assert.Null(Tachyon.Core.PlayerUi.PlayerSources.ChapterTarget(new System.Collections.Generic.List<BookPart>(), b.Chapters, 0, 1));
        }
    }
}
