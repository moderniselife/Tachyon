using System;
using System.Linq;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class MusicBookRequestsTests
    {
        const string Search = @"{""artists"":[{""mbid"":""ar1"",""name"":""Daft Punk"",""disambiguation"":""duo"",""country"":""FR""}],
          ""albums"":[{""mbid"":""al1"",""title"":""Discovery"",""artist"":""Daft Punk"",""year"":2001,""type"":""Album"",""studio"":true,""cover"":""https://img/c.jpg"",""requested"":""pending""}]}";

        const string MineMusic = @"{""canManage"":true,""requests"":[
          {""id"":""m1"",""kind"":""artist"",""mbid"":""ar1"",""title"":""Daft Punk"",""watch"":true,""status"":""pending""},
          {""id"":""m2"",""kind"":""album"",""mbid"":""al1"",""title"":""Discovery"",""artist"":""Daft Punk"",""year"":2001,""parentId"":""m1"",""status"":""sent""},
          {""id"":""m3"",""kind"":""track"",""mbid"":""t1"",""title"":""One More Time"",""parentId"":""m1"",""status"":""sent""}]}";

        const string Books = @"{""books"":[{""work"":""OL1W"",""title"":""Dune"",""author"":""Frank Herbert"",""year"":1965,""requested"":null,""inLibrary"":false}]}";

        static PathStub Server() => new PathStub()
            .On("GET", "/requests/status", @"{""enabled"":true,""canRequest"":true,""music"":true,""books"":true}")
            .On("GET", "/requests", @"{""items"":[]}")
            .On("GET", "/music/catalog/search", Search)
            .On("GET", "/music/requests", MineMusic)
            .On("POST", "/music/requests", @"{""id"":""m9"",""status"":""pending"",""title"":""x""}")
            .On("POST", "/music/requests/m1/approve", "{}")
            .On("DELETE", "/music/requests/m1", (string)null, System.Net.HttpStatusCode.NoContent)
            .On("GET", "/music/catalog/artists/ar1/albums", @"{""albums"":[{""mbid"":""al1"",""title"":""Discovery""}]}")
            .On("GET", "/books/catalog/search", Books)
            .On("GET", "/books/requests", @"{""canManage"":false,""requests"":[{""id"":""b1"",""kind"":""ebook"",""work"":""OL1W"",""title"":""Dune"",""author"":""Frank Herbert"",""status"":""searching""}]}")
            .On("POST", "/books/requests", @"{""status"":""approved""}");

        [Fact]
        public void Words_for_status_and_lines()
        {
            Assert.Equal("Waiting for approval", RqLogic.StatusLabel("pending"));
            Assert.Equal("Looking for it", RqLogic.StatusLabel("searching"));
            Assert.Equal("In your library", RqLogic.StatusLabel("available"));
            Assert.Equal("Couldn't find it", RqLogic.StatusLabel("failed"));
            Assert.Equal("odd", RqLogic.StatusLabel("odd"));
            Assert.Equal("Band · 2019 · Album", RqLogic.AlbumMeta(new RqMusicAlbum { Artist = "Band", Year = 2019, Studio = true, Type = "Album" }));
            Assert.Equal("2019 · EP", RqLogic.AlbumMeta(new RqMusicAlbum { Year = 2019, Type = "EP" }));
            Assert.Equal("Live", RqLogic.AlbumMeta(new RqMusicAlbum { Type = "Live" }));
            Assert.Equal("Artist · duo · FR", RqLogic.ArtistMeta(new RqMusicArtist { Disambiguation = "duo", Country = "FR" }));
            Assert.Equal("Audiobook", RqLogic.BookKindLabel("audiobook"));
            Assert.Equal("E-book", RqLogic.BookKindLabel("ebook"));
            Assert.Equal("Frank Herbert · 1965", RqLogic.BookMeta("Frank Herbert", 1965));
            Assert.Equal("Discovery · 5:20", RqLogic.SongMeta(new RqMusicSong { Album = "Discovery", Seconds = 320 }, true));
            Assert.Equal("5:05", RqLogic.SongMeta(new RqMusicSong { Album = "Discovery", Seconds = 305 }, false));
            Assert.Equal("Artist, and new albums", RqLogic.RequestMeta(new RqMusicRequest { Kind = "artist", Watch = true }, false));
            Assert.Equal("Artist, every studio album · Sam", RqLogic.RequestMeta(new RqMusicRequest { Kind = "artist", UserName = "Sam" }, true));
            Assert.Equal("E-book · Frank Herbert", RqLogic.BookRequestMeta(new RqBookRequest { Kind = "ebook", Author = "Frank Herbert", UserName = "Sam" }, false));
            Assert.Equal("ready", RqLogic.Tone("available"));
            Assert.Equal("wait", RqLogic.Tone("pending"));
            Assert.Equal("muted", RqLogic.Tone("declined"));
            Assert.Equal("accent", RqLogic.Tone("sent"));
        }

        [Fact]
        public async Task Music_search_finds_artists_and_albums()
        {
            var h = Server();
            var vm = new MusicRequestsVm(h.Api()) { Debounce = TimeSpan.Zero };
            await vm.OnQueryAsync("daft", true);
            Assert.Equal(RequestSearchState.Done, vm.State);
            Assert.Equal("Daft Punk", vm.Results.Artists.Single().Name);
            Assert.Equal("pending", vm.Results.Albums.Single().Requested);
            Assert.Equal("daft", h.To("GET", "/music/catalog/search").Single().Uri.Query.Split('=').Last());
            await vm.OnQueryAsync("d");
            Assert.Null(vm.Results);
            Assert.Equal(RequestSearchState.Idle, vm.State);
        }

        [Fact]
        public async Task Your_music_list_leaves_out_the_albums_an_artist_request_brought()
        {
            var h = Server();
            var vm = new MusicRequestsVm(h.Api());
            await vm.RefreshAsync();
            Assert.Equal(new[] { "m1", "m2" }, RqLogic.Own(vm.Mine.Requests).Select(r => r.Id));
            Assert.True(vm.Mine.CanManage);
            Assert.Equal(new[] { "m1" }, vm.Waiting.Select(r => r.Id)); // a manager also sees what waits for a yes
            Assert.Contains(h.To("GET", "/music/requests"), r => r.Uri.Query.Contains("scope=all"));
        }

        [Fact]
        public async Task Asking_for_an_artist_sends_watch_and_remembers_the_answer()
        {
            var h = Server();
            var vm = new MusicRequestsVm(h.Api());
            await vm.RequestAsync("artist", "ar1");
            var body = JObject.Parse(h.To("POST", "/music/requests").Single().Body);
            Assert.Equal("artist", (string)body["kind"]);
            Assert.Equal("ar1", (string)body["mbid"]);
            Assert.True((bool)body["watch"]);
            Assert.Equal("pending", vm.AskedStatus("artist", "ar1", null));
            Assert.Null(vm.Pending);

            vm.Watch = false;
            await vm.RequestAsync("album", "al1");
            Assert.False((bool)JObject.Parse(h.To("POST", "/music/requests").Last().Body)["watch"]);
        }

        [Fact]
        public async Task Music_actions_use_the_right_verbs()
        {
            var h = Server();
            var vm = new MusicRequestsVm(h.Api());
            await vm.ActAsync(new RqMusicRequest { Id = "m1" }, "approve");
            await vm.ActAsync(new RqMusicRequest { Id = "m1" }, "remove");
            Assert.Single(h.To("POST", "/music/requests/m1/approve"));
            Assert.Single(h.To("DELETE", "/music/requests/m1"));
        }

        [Fact]
        public async Task An_artists_albums_fold_out_and_back()
        {
            var h = Server();
            var vm = new MusicRequestsVm(h.Api());
            await vm.ToggleAlbumsAsync("ar1");
            Assert.Equal("Discovery", vm.Albums["ar1"].Albums.Single().Title);
            await vm.ToggleAlbumsAsync("ar1");
            Assert.False(vm.Albums.ContainsKey("ar1"));
        }

        [Fact]
        public async Task A_failed_music_request_says_why_and_frees_the_button()
        {
            var h = new PathStub().On("POST", "/music/requests", "{\"error\":\"No.\"}", System.Net.HttpStatusCode.BadRequest);
            var vm = new MusicRequestsVm(h.Api());
            await vm.RequestAsync("album", "al1");
            Assert.NotNull(vm.Error);
            Assert.Null(vm.Pending);
            Assert.False(vm.Asked.ContainsKey("album-al1"));
        }

        [Fact]
        public async Task Book_search_asks_for_the_chosen_form_and_requests_it()
        {
            var h = Server();
            var vm = new BookRequestsVm(h.Api()) { Debounce = TimeSpan.Zero };
            await vm.OnQueryAsync("dune", true);
            Assert.Contains("kind=audiobook", h.To("GET", "/books/catalog/search").Single().Uri.Query);
            Assert.Equal("Request audiobook", vm.ButtonLabel(vm.Results.Books[0]));

            await vm.ChooseKindAsync("ebook");
            Assert.Contains("kind=ebook", h.To("GET", "/books/catalog/search").Last().Uri.Query);
            Assert.Equal("Request e-book", vm.ButtonLabel(vm.Results.Books[0]));

            await vm.RequestAsync(vm.Results.Books[0]);
            var body = JObject.Parse(h.To("POST", "/books/requests").Single().Body);
            Assert.Equal("ebook", (string)body["kind"]);
            Assert.Equal("OL1W", (string)body["work"]);
            Assert.Equal("approved", vm.AskedStatus(vm.Results.Books[0]));
            Assert.Equal("searching", vm.Mine.Requests.Single().Status);
        }

        [Fact]
        public async Task Book_requests_can_be_taken_back()
        {
            var h = Server().On("DELETE", "/books/requests/b1", (string)null, System.Net.HttpStatusCode.NoContent);
            var vm = new BookRequestsVm(h.Api());
            await vm.ActAsync(new RqBookRequest { Id = "b1" }, "remove");
            Assert.Single(h.To("DELETE", "/books/requests/b1"));
        }

        [Fact]
        public async Task The_tabs_switch_and_search_the_typed_text_there()
        {
            var h = Server();
            var vm = new RequestsVm(h.Api(), "dune") { Debounce = TimeSpan.Zero };
            await vm.StartAsync();
            Assert.True(vm.HasTabs);
            Assert.Equal("", vm.Section);

            await vm.ShowAsync("books");
            Assert.True(vm.IsBooks);
            Assert.Equal("Dune", vm.BooksVm.Results.Books.Single().Title);
            Assert.NotNull(vm.BooksVm.Mine);

            await vm.OnQueryAsync("daft", true); // typing now searches books
            Assert.Contains("q=daft", h.To("GET", "/books/catalog/search").Last().Uri.Query);

            await vm.ShowAsync("music");
            Assert.Equal("Daft Punk", vm.MusicVm.Results.Artists.Single().Name);
            await vm.ShowAsync("");
            Assert.Equal("", vm.Section);
        }

        [Fact]
        public async Task The_page_hears_about_a_tab_changing_underneath()
        {
            var h = Server();
            var vm = new RequestsVm(h.Api()) { Debounce = TimeSpan.Zero };
            var heard = 0;
            vm.PropertyChanged += (s, e) => { if (e.PropertyName == nameof(RequestsVm.MusicVm)) heard++; };
            await vm.ShowAsync("music");
            await vm.MusicVm.RequestAsync("album", "al1");
            Assert.True(heard > 0);
        }

        [Fact]
        public async Task An_artist_page_loads_and_requests_with_new_albums()
        {
            var h = Server().On("GET", "/music/catalog/artists/ar1",
                @"{""artist"":{""mbid"":""ar1"",""name"":""Daft Punk"",""country"":""FR""},""songs"":[{""id"":""t1"",""title"":""One More Time"",""seconds"":320}],
                   ""albums"":[{""mbid"":""al1"",""title"":""Discovery""}],""singles"":[],""otherAlbums"":[]}");
            var vm = new MusicToRequestVm(h.Api(), "ar1", false);
            await vm.StartAsync();
            Assert.Equal("Daft Punk", vm.Artist.Artist.Name);
            Assert.Equal("One More Time", vm.Artist.Songs.Single().Title);
            await vm.RequestAsync("artist", "ar1", "artist");
            Assert.True((bool)JObject.Parse(h.To("POST", "/music/requests").Single().Body)["watch"]);
            Assert.Equal("pending", vm.AskedStatus("artist", null));
            await vm.RequestAsync("track", "t1", "t1");
            Assert.Equal("track", (string)JObject.Parse(h.To("POST", "/music/requests").Last().Body)["kind"]);
        }

        [Fact]
        public async Task An_album_page_loads_and_a_missing_one_says_so()
        {
            var h = Server().On("GET", "/music/catalog/albums/al1", @"{""album"":{""mbid"":""al1"",""title"":""Discovery"",""inLibrary"":true},""songs"":[{""id"":""t1"",""title"":""One More Time"",""position"":1}]}");
            var vm = new MusicToRequestVm(h.Api(), "al1", true);
            await vm.StartAsync();
            Assert.True(vm.AlbumPage.Album.InLibrary);
            Assert.Equal(1, vm.AlbumPage.Songs.Single().Position);

            var gone = new MusicToRequestVm(h.Api(), "nope", true);
            await gone.StartAsync();
            Assert.False(gone.Loading);
            Assert.NotNull(gone.LoadError);
        }
    }
}

namespace Tachyon.Core.Tests
{
    public class PlaylistImportTests
    {
        const string Imports = @"{""enabled"":true,""youtube"":true,""limit"":{""daily"":200,""used"":200,""remaining"":0},
          ""imports"":[{""id"":""7"",""playlistId"":""3"",""title"":""Road trip"",""syncMode"":""mirror"",""state"":""working"",""maxTracks"":2000,
            ""progress"":{""total"":800,""ready"":52,""requested"":148,""queued"":600,""finding"":0,""notFound"":1},
            ""progressText"":""52 of 800 ready, 148 requested, 600 waiting for tomorrow"",
            ""limitMessage"":""Today's limit of 200 songs is used up."",
            ""unmatched"":[{""position"":4,""title"":""Song"",""artist"":""Band"",""reason"":""No match"",""status"":""not_found""}]}]}";

        static PathStub Server() => new PathStub()
            .On("GET", "/music/imports", Imports)
            .On("POST", "/music/imports", @"{""id"":""8"",""state"":""fetching""}")
            .On("PUT", "/music/imports/7", @"{""id"":""7""}")
            .On("DELETE", "/music/imports/7", (string)null, System.Net.HttpStatusCode.NoContent);

        [Fact]
        public async Task Reads_the_imports_and_their_queue()
        {
            var vm = new PlaylistImportVm(Server().Api());
            await vm.RefreshAsync();
            var i = vm.Data.Imports.Single();
            Assert.Equal(600, i.Progress.Queued);
            Assert.Equal("52 of 800 ready, 148 requested, 600 waiting for tomorrow", i.ProgressText);
            Assert.Equal("No match", i.Unmatched.Single().Reason);
            Assert.Equal(200, vm.Data.Limit.Daily);
            Assert.True(vm.AnyBusy);
            Assert.Equal(52.0 / 800, i.Progress.Fraction, 4);
        }

        [Fact]
        public async Task An_older_server_without_imports_leaves_the_section_empty()
        {
            var vm = new PlaylistImportVm(new PathStub().Api());
            await vm.RefreshAsync();
            Assert.Null(vm.Data);
            Assert.True(vm.Available);
        }

        [Fact]
        public async Task A_poll_that_changes_nothing_does_not_redraw()
        {
            var vm = new PlaylistImportVm(Server().Api());
            await vm.RefreshAsync();
            var changes = 0;
            vm.PropertyChanged += (s, e) => changes++;
            await vm.RefreshAsync();
            Assert.Equal(0, changes);
        }

        [Fact]
        public async Task Starting_sends_the_link_and_the_sync_choice()
        {
            var h = Server();
            var vm = new PlaylistImportVm(h.Api()) { Url = "https://music.youtube.com/playlist?list=PLabc" };
            vm.Mode = "add";
            await vm.StartAsync();
            var body = JObject.Parse(h.To("POST", "/music/imports").Single().Body);
            Assert.Equal("https://music.youtube.com/playlist?list=PLabc", (string)body["url"]);
            Assert.Equal("add", (string)body["syncMode"]);
            Assert.Equal("", vm.Url);
            Assert.False(vm.Starting);
            // not a playlist link: nothing is sent
            vm.Url = "https://example.com/?list=1";
            await vm.StartAsync();
            Assert.Single(h.To("POST", "/music/imports"));
        }

        [Fact]
        public async Task Changing_sync_and_stopping_use_the_right_verbs()
        {
            var h = Server();
            var vm = new PlaylistImportVm(h.Api());
            await vm.RefreshAsync();
            var i = vm.Data.Imports.Single();
            await vm.SetSyncAsync(i, "off");
            Assert.Equal("off", (string)JObject.Parse(h.To("PUT", "/music/imports/7").Single().Body)["syncMode"]);
            await vm.StopAsync(i);
            Assert.Single(h.To("DELETE", "/music/imports/7"));
        }

        [Fact]
        public void Words_and_link_checks()
        {
            Assert.True(RqImportLogic.LooksLikePlaylistLink(" https://www.youtube.com/watch?v=x&list=PLabc "));
            Assert.True(RqImportLogic.LooksLikePlaylistLink("music.youtube.com/playlist?list=PLabc"));
            Assert.False(RqImportLogic.LooksLikePlaylistLink("https://www.youtube.com/watch?v=x"));
            Assert.False(RqImportLogic.LooksLikePlaylistLink("https://example.com/?list=1"));
            Assert.Equal("Reading the playlist…", RqImportLogic.Status(new RqPlaylistImport { State = "fetching" }));
            Assert.Equal("It is private.", RqImportLogic.Status(new RqPlaylistImport { State = "failed", Error = "It is private." }));
            Assert.Equal(new[] { "off", "add", "mirror" }, RqImportLogic.SyncChoices.Select(c => c.Mode));
        }
    }
}
