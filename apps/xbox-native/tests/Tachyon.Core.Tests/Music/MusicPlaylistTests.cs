using System.Linq;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class MusicPlaylistTests
    {
        const string Detail = @"{""id"":""7"",""name"":""Road"",""trackCount"":2,""durationMs"":360000,""covers"":[""/art/a""],""importId"":""9"",""waiting"":3,
            ""items"":[{""itemId"":""11"",""id"":""t1"",""title"":""One"",""artist"":""A"",""album"":""X"",""albumId"":""a"",""durationMs"":180000},
                       {""itemId"":""12"",""id"":""t2"",""title"":""Two"",""artist"":""A"",""album"":""X"",""albumId"":""a""}]}";

        [Fact]
        public async Task The_list_loads_with_covers_and_counts_and_the_imports_beside_it()
        {
            var h = new PathStub()
                .On("GET", "/music/playlists", @"{""items"":[{""id"":""7"",""name"":""Road"",""trackCount"":2,""durationMs"":1,""covers"":[""/art/a""]}]}")
                .On("GET", "/music/imports", @"{""enabled"":true,""youtube"":true,""limit"":{""daily"":200,""used"":0,""remaining"":200},""imports"":[]}");
            var vm = new MusicPlaylistsVm(h.Api());
            await vm.StartAsync();
            Assert.Equal("Road", vm.Playlists.Single().Name);
            Assert.Equal("/art/a", MusicPlaylistLogic.Cover(vm.Playlists.Single().Covers));
            Assert.Equal("2 tracks", MusicPlaylistLogic.CountLine(2));
            Assert.True(vm.Import.Available);
        }

        [Fact]
        public async Task Creating_sends_the_trimmed_name_and_reloads()
        {
            var h = new PathStub()
                .On("POST", "/music/playlists", @"{""id"":""8"",""name"":""New"",""items"":[]}")
                .On("GET", "/music/playlists", @"{""items"":[]}");
            var vm = new MusicPlaylistsVm(h.Api());
            Assert.Equal("8", await vm.CreateAsync("  New "));
            Assert.Equal("New", (string)JObject.Parse(h.To("POST", "/music/playlists").Single().Body)["name"]);
            Assert.Null(await vm.CreateAsync("   "));
            Assert.Single(h.To("POST", "/music/playlists"));
        }

        [Fact]
        public async Task The_page_shows_the_songs_still_on_their_way_and_the_import()
        {
            var h = new PathStub()
                .On("GET", "/music/playlists/7", Detail)
                .On("GET", "/music/imports", @"{""imports"":[{""id"":""9"",""playlistId"":""7"",""title"":""Road"",""state"":""working"",""syncMode"":""add"",""progressText"":""2 of 5 ready"",""progress"":{""total"":5,""ready"":2},""unmatched"":[{""position"":4,""title"":""Lost"",""reason"":""No match""}]}]}");
            var vm = new MusicPlaylistVm(h.Api(), "7");
            await vm.StartAsync();
            Assert.Equal(3, vm.Detail.Waiting);
            Assert.Contains("3 songs are still on their way", MusicPlaylistLogic.WaitingText(vm.Detail.Waiting));
            Assert.Null(MusicPlaylistLogic.WaitingText(0));
            Assert.Equal("add", vm.ImportInfo.SyncMode);
            Assert.Single(vm.ImportInfo.Unmatched);
            Assert.True(vm.NeedsPolling);
        }

        [Fact]
        public async Task Polling_picks_up_a_song_that_arrived()
        {
            var calls = 0;
            var h = new PathStub()
                .On("GET", "/music/playlists/7", s => ++calls == 1 ? Detail : Detail.Replace(@"""waiting"":3", @"""waiting"":2").Replace(@"""items"":[", @"""items"":[{""itemId"":""10"",""id"":""t0"",""title"":""Zero"",""artist"":""A"",""album"":""X""},"))
                .On("GET", "/music/imports", @"{""imports"":[]}");
            var vm = new MusicPlaylistVm(h.Api(), "7");
            await vm.StartAsync();
            await vm.PollAsync();
            Assert.Equal(2, vm.Detail.Waiting);
            Assert.Equal(new[] { "10", "11", "12" }, vm.Detail.Items.Select(i => i.ItemId));
        }

        [Fact]
        public async Task A_finished_playlist_is_not_polled()
        {
            var h = new PathStub().On("GET", "/music/playlists/7", Detail.Replace(@"""waiting"":3", @"""waiting"":0").Replace(@",""importId"":""9""", ""));
            var vm = new MusicPlaylistVm(h.Api(), "7");
            await vm.StartAsync();
            Assert.False(vm.NeedsPolling);
            await vm.PollAsync();
            Assert.Single(h.To("GET", "/music/playlists/7"));
        }

        [Fact]
        public void Moving_an_entry_keeps_the_others_in_order()
        {
            var ids = new[] { "a", "b", "c" };
            Assert.Equal(new[] { "b", "a", "c" }, MusicPlaylistLogic.Moved(ids, 1, 0));
            Assert.Equal(new[] { "b", "c", "a" }, MusicPlaylistLogic.Moved(ids, 0, 2));
            Assert.Equal(ids, MusicPlaylistLogic.Moved(ids, 0, 5));
        }

        [Fact]
        public async Task Move_rename_remove_and_delete_use_the_playlist_routes()
        {
            var h = new PathStub()
                .On("GET", "/music/playlists/7", Detail)
                .On("GET", "/music/imports", @"{""imports"":[]}")
                .On("PUT", "/music/playlists/7/order", Detail)
                .On("PATCH", "/music/playlists/7", Detail.Replace("Road", "Trip"))
                .On("DELETE", "/music/playlists/7/tracks/11", s => (System.Net.HttpStatusCode.NoContent, (string)null))
                .On("DELETE", "/music/playlists/7", s => (System.Net.HttpStatusCode.NoContent, (string)null));
            var vm = new MusicPlaylistVm(h.Api(), "7");
            await vm.StartAsync();
            await vm.MoveAsync("12", -1);
            Assert.Equal(new[] { "12", "11" }, JObject.Parse(h.To("PUT", "/music/playlists/7/order").Single().Body)["itemIds"].Select(t => (string)t));
            await vm.MoveAsync("11", -1); // already first: nothing is sent
            Assert.Single(h.To("PUT", "/music/playlists/7/order"));
            await vm.RenameAsync(" Trip ");
            Assert.Equal("Trip", (string)JObject.Parse(h.To("PATCH", "/music/playlists/7").Single().Body)["name"]);
            await vm.RemoveAsync("11");
            Assert.Single(h.To("DELETE", "/music/playlists/7/tracks/11"));
            Assert.True(await vm.DeleteAsync());
        }

        [Fact]
        public async Task Add_to_playlist_adds_or_makes_a_new_one()
        {
            var h = new PathStub()
                .On("GET", "/music/playlists", @"{""items"":[{""id"":""7"",""name"":""Road"",""trackCount"":4}]}")
                .On("POST", "/music/playlists/7/tracks", Detail)
                .On("POST", "/music/playlists", Detail);
            var vm = new AddToMusicPlaylistVm(h.Api());
            var list = await vm.LoadAsync();
            Assert.Equal(("7", 4), (list.Single().Id, list.Single().Count));
            Assert.Equal("Added to the playlist", await vm.AddAsync("7", null, new[] { "t1", "t2" }));
            Assert.Equal(new[] { "t1", "t2" }, JObject.Parse(h.To("POST", "/music/playlists/7/tracks").Single().Body)["trackIds"].Select(t => (string)t));
            Assert.Equal("Made \"Mix\"", await vm.AddAsync(null, "Mix", new[] { "t1" }));
            Assert.Equal("Mix", (string)JObject.Parse(h.To("POST", "/music/playlists").Single().Body)["name"]);
        }

        [Fact]
        public async Task Play_and_shuffle_ask_the_server_to_queue_the_playlist()
        {
            var h = new PathStub().On("POST", "/music/queue", @"{""items"":[{""id"":""t2"",""title"":""Two"",""url"":""/x""}],""index"":0}");
            await MusicQueues.PlaylistAsync(h.Api(), "7", true, "t2");
            var body = JObject.Parse(h.To("POST", "/music/queue").Single().Body);
            Assert.Equal("7", (string)body["playlistId"]);
            Assert.True((bool)body["shuffle"]);
            Assert.Equal("t2", (string)body["startTrackId"]);
        }
    }
}
