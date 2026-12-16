using System.Linq;
using System.Threading.Tasks;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class PhotosTests
    {
        const string Page1 = @"{""items"":[
            {""id"":""p1"",""takenAt"":""2024-05-17T10:00:00Z"",""folder"":""Holiday"",""name"":""a.jpg"",""thumb"":""/api/v1/photos/p1/thumb"",""width"":4000,""height"":3000},
            {""id"":""p2"",""takenAt"":""2024-05-02T10:00:00Z"",""name"":""b.jpg"",""thumb"":""/api/v1/photos/p2/thumb""},
            {""id"":""p3"",""takenAt"":""2024-03-30T10:00:00Z"",""name"":""c.jpg"",""thumb"":""/api/v1/photos/p3/thumb""}],""nextCursor"":""c2""}";
        const string Page2 = @"{""items"":[{""id"":""p4"",""takenAt"":"""",""name"":""d.jpg"",""thumb"":""/t""}]}";

        [Fact]
        public void Months_are_named_and_a_heading_starts_each_one()
        {
            var photos = TachyonJson.Deserialize<Page<PhotoCard>>(Page1).Items;
            photos.Add(new PhotoCard { Id = "p4", TakenAt = "" });
            var headers = PhotoLogic.Headers(photos);
            Assert.Equal(new[] { 0, 2, 3 }, headers.Keys.OrderBy(k => k).ToArray());
            Assert.Equal("May 2024", headers[0]);
            Assert.Equal("March 2024", headers[2]);
            Assert.Equal("Undated", headers[3]);
        }

        [Theory]
        [InlineData("2024-05-17T10:00:00Z", "2024-05")]
        [InlineData("2024-5-17", "")]
        [InlineData("", "")]
        [InlineData("abcd-ef", "")]
        public void A_month_key_needs_a_real_date(string takenAt, string key) => Assert.Equal(key, PhotoLogic.MonthKey(takenAt));

        [Fact]
        public void A_month_that_is_not_one_is_left_as_it_was_written()
        {
            Assert.Equal("2024-13", PhotoLogic.MonthLabel("2024-13"));
            Assert.Equal("December 1999", PhotoLogic.MonthLabel("1999-12"));
        }

        [Fact]
        public void The_viewer_asks_for_a_screen_sized_picture_and_says_where_you_are()
        {
            Assert.Equal("/api/v1/photos/p1/image?w=1920", PhotoLogic.LargeUrl("p1"));
            var p = new PhotoCard { TakenAt = "2024-05-17T10:00:00Z", Folder = "Holiday" };
            Assert.Equal("2024-05-17  ·  Holiday  ·  3 / 120", PhotoLogic.Caption(p, 2, 120));
            Assert.Equal("1 / 1", PhotoLogic.Caption(new PhotoCard(), 0, 1));
        }

        [Fact]
        public void Next_and_previous_stop_at_the_ends_and_a_slideshow_loops_once_all_is_loaded()
        {
            Assert.Equal(0, PhotoLogic.Step(0, -1, 5));
            Assert.Equal(4, PhotoLogic.Step(4, 1, 5));
            Assert.Equal(3, PhotoLogic.Step(2, 1, 5));
            Assert.Equal(0, PhotoLogic.Step(0, 1, 0));
            Assert.Equal(3, PhotoLogic.SlideshowNext(2, 5, false));
            Assert.Equal(4, PhotoLogic.SlideshowNext(4, 5, false)); // waits for the next page
            Assert.Equal(0, PhotoLogic.SlideshowNext(4, 5, true));
        }

        [Fact]
        public async Task The_timeline_loads_page_after_page_and_asks_for_its_own_library()
        {
            var h = new PathStub().On("GET", "/photos", s => s.Uri.Query.Contains("cursor=c2") ? Page2 : Page1);
            var vm = new PhotosVm(h.Api(), "lib9");
            await vm.StartAsync();
            Assert.Equal(3, vm.Items.Count);
            Assert.False(vm.Done);
            await vm.LoadMoreAsync();
            Assert.Equal(4, vm.Items.Count);
            Assert.True(vm.Done);
            var first = h.To("GET", "/photos").First();
            Assert.Contains("library=lib9", first.Uri.Query);
            Assert.Contains("limit=120", first.Uri.Query);
            await vm.LoadMoreAsync(); // at the end: nothing more is asked
            Assert.Equal(2, h.To("GET", "/photos").Count());
        }

        [Fact]
        public async Task A_failed_page_says_so_and_can_be_tried_again()
        {
            var h = new PathStub().On("GET", "/photos", s => (System.Net.HttpStatusCode.InternalServerError, @"{""error"":{""code"":""x"",""message"":""Photos are not ready.""}}"));
            var vm = new PhotosVm(h.Api(), "lib9");
            await vm.StartAsync();
            Assert.Equal("Photos are not ready.", vm.Error);
            Assert.False(vm.Loading);
            Assert.False(vm.IsEmpty);
        }

        [Fact]
        public async Task An_empty_library_is_empty()
        {
            var h = new PathStub().On("GET", "/photos", @"{""items"":[]}");
            var vm = new PhotosVm(h.Api(), "lib9");
            await vm.StartAsync();
            Assert.True(vm.IsEmpty);
        }
    }
}
