using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class MusicTests
    {
        const string AlbumsPage1 = @"{""items"":[{""id"":""a1"",""title"":""One"",""artist"":""Band"",""year"":2019,""art"":{""poster"":""/art/a1""}}],""nextCursor"":""c1""}";
        const string AlbumsPage2 = @"{""items"":[{""id"":""a2"",""title"":""Two"",""artist"":""Band""}],""nextCursor"":null}";

        [Fact]
        public async Task Albums_page_to_the_end_with_the_library_sort_and_cursor()
        {
            var calls = 0;
            var h = new PathStub()
                .On("GET", "/music/albums", s => ++calls == 1 ? AlbumsPage1 : AlbumsPage2)
                .On("GET", "/music/artists", @"{""items"":[{""id"":""r1"",""name"":""Band"",""albumCount"":2}],""nextCursor"":null}")
                .On("GET", "/music/discover", @"{""rows"":[{""id"":""x"",""title"":""Because"",""items"":[{""id"":""a1"",""title"":""One""}]},{""id"":""y"",""title"":""Empty"",""items"":[]}]}");
            var vm = new MusicLibraryVm(h.Api(), "lib7");
            await vm.StartAsync();
            Assert.Single(vm.Albums.Items);
            Assert.False(vm.Albums.Done);
            await vm.Albums.LoadMoreAsync();
            Assert.Equal(new[] { "a1", "a2" }, vm.Albums.Items.Select(a => a.Id));
            Assert.True(vm.Albums.Done);
            var sent = h.To("GET", "/music/albums").ToList();
            Assert.Equal("?library=lib7&sort=title&limit=100", sent[0].Uri.Query);
            Assert.Equal("?library=lib7&sort=title&cursor=c1&limit=100", sent[1].Uri.Query);
            Assert.Equal("Band", vm.Artists.Items.Single().Name);
            Assert.Equal("Because", vm.Picks.Single().Title);   // a row with nothing in it is left out
            Assert.Equal("?library=lib7", h.To("GET", "/music/discover").Single().Uri.Query);
        }

        [Fact]
        public async Task A_failed_picks_load_does_not_hide_the_albums()
        {
            var h = new PathStub().On("GET", "/music/albums", AlbumsPage2).On("GET", "/music/artists", @"{""items"":[]}");
            var vm = new MusicLibraryVm(h.Api(), "l");
            await vm.StartAsync();
            Assert.Single(vm.Albums.Items);
            Assert.Null(vm.Picks);
            Assert.NotNull(vm.PicksError);
            Assert.Null(vm.Albums.Error);
        }

        [Fact]
        public async Task A_failed_page_can_be_tried_again()
        {
            var calls = 0;
            var h = new PathStub().On("GET", "/music/artists", s => ++calls == 1 ? (System.Net.HttpStatusCode.InternalServerError, "{}") : (System.Net.HttpStatusCode.OK, @"{""items"":[{""id"":""r"",""name"":""X""}]}"));
            var vm = new MusicLibraryVm(h.Api(), "l");
            await vm.Artists.LoadMoreAsync();
            Assert.NotNull(vm.Artists.Error);
            await vm.Artists.LoadMoreAsync();
            Assert.Null(vm.Artists.Error);
            Assert.Single(vm.Artists.Items);
        }

        [Fact]
        public async Task An_album_reads_its_tracks_and_a_missing_one_gives_a_plain_error()
        {
            var h = new PathStub().On("GET", "/music/albums/a1", @"{""id"":""a1"",""title"":""One"",""artist"":""Band"",""discs"":2,""trackCount"":2,""durationMs"":600000,""tracks"":[{""id"":""t1"",""title"":""Hi"",""disc"":2,""track"":4,""durationMs"":1000,""artist"":""Guest""}]}");
            var vm = new MusicDetailVm<AlbumDetail>(() => h.Api().AlbumAsync("a1"));
            await vm.StartAsync();
            Assert.Equal("t1", vm.Value.Tracks.Single().Id);
            Assert.Equal("2.4", MusicLogic.TrackNumber(vm.Value.Tracks[0], vm.Value.Discs));
            Assert.Equal("Guest", MusicLogic.TrackArtist(vm.Value.Tracks[0], vm.Value.Artist));
            var missing = new MusicDetailVm<ArtistDetail>(() => h.Api().ArtistAsync("nope"));
            await missing.StartAsync();
            Assert.Null(missing.Value);
            Assert.False(string.IsNullOrWhiteSpace(missing.Error));
        }

        [Fact]
        public async Task The_queue_asks_for_the_album_shuffle_and_the_codecs_this_console_plays()
        {
            var h = new PathStub().On("POST", "/music/queue", @"{""items"":[{""id"":""t1"",""title"":""A"",""url"":""/api/v1/music/tracks/1/stream""},{""id"":""t2"",""title"":""B"",""url"":""/x""}],""index"":0}");
            var q = await MusicQueues.AlbumAsync(h.Api(), "a1", true, "t2");
            Assert.Equal(2, q.Items.Count);
            var body = JObject.Parse(h.To("POST", "/music/queue").Single().Body);
            Assert.Equal("a1", (string)body["albumId"]);
            Assert.True((bool)body["shuffle"]);
            Assert.Equal("t2", (string)body["startTrackId"]);
            Assert.Contains("flac", body["profile"]["audioCodecs"].Select(t => (string)t));
            Assert.Null(body["artistId"]);

            await MusicQueues.ArtistAsync(h.Api(), "r1", false);
            var second = JObject.Parse(h.To("POST", "/music/queue").Last().Body);
            Assert.Equal("r1", (string)second["artistId"]);
            Assert.Null(second["shuffle"]);
        }

        [Fact]
        public void The_queue_starts_at_the_asked_track_else_the_servers_index()
        {
            var q = new MusicQueue { Index = 1, Items = new List<QueueItem> { new QueueItem { Id = "a" }, new QueueItem { Id = "b" }, new QueueItem { Id = "c" } } };
            Assert.Equal(2, MusicLogic.StartIndex(q, "c"));
            Assert.Equal(1, MusicLogic.StartIndex(q, "zzz"));
            Assert.Equal(1, MusicLogic.StartIndex(q));
            Assert.Equal(0, MusicLogic.StartIndex(new MusicQueue()));
            q.Index = 99;
            Assert.Equal(2, MusicLogic.StartIndex(q));
        }

        [Fact]
        public void Previous_restarts_the_track_after_three_seconds_else_goes_back()
        {
            Assert.Equal(2, MusicLogic.PreviousIndex(3001, 2, out var restart));
            Assert.True(restart);
            Assert.Equal(1, MusicLogic.PreviousIndex(2000, 2, out restart));
            Assert.False(restart);
            Assert.Equal(0, MusicLogic.PreviousIndex(500, 0, out restart));
            Assert.True(restart);
        }

        [Fact]
        public void Lines_and_volume()
        {
            Assert.Equal("Band · 2019", MusicLogic.AlbumLine(new AlbumCard { Artist = "Band", Year = 2019 }));
            Assert.Equal("Band", MusicLogic.AlbumLine(new AlbumCard { Artist = "Band" }));
            Assert.Equal("3 albums", MusicLogic.ArtistLine(new ArtistCard { AlbumCount = 3 }));
            Assert.Equal("1 album", MusicLogic.ArtistLine(new ArtistCard { AlbumCount = 1 }));
            Assert.Equal("Solo", MusicLogic.ArtistLine(new ArtistCard { Meta = "Solo" }));
            Assert.Equal("2019 · Rock · 12 tracks · 45 min", MusicLogic.AlbumMeta(new AlbumDetail { Year = 2019, Genre = "Rock", TrackCount = 12, DurationMs = 2700000 }));
            Assert.Equal("-", MusicLogic.TrackNumber(new MusicTrack(), 1));
            Assert.Equal(0.5, MusicLogic.Fraction(50, 100));
            Assert.Equal(0, MusicLogic.Fraction(50, 0));
            Assert.Equal(1.0, MusicLogic.GainVolume(null));
            Assert.Equal(1.0, MusicLogic.GainVolume(new ReplayGain { TrackGain = 3 }));
            Assert.Equal(0.5, MusicLogic.GainVolume(new ReplayGain { AlbumGain = -6.0206 }), 3);
            Assert.Equal("Band · Album", MusicLogic.NowLine(new QueueItem { Artist = "Band", Album = "Album" }));
        }

        static AppSettings Signed(string profile, string server = "https://tachyon.example") => new AppSettings
        {
            ServerUrl = server, Token = "t", ProfileId = profile,
            Profiles = new List<Profile> { new Profile { Id = "p1" }, new Profile { Id = "p2" } },
        };

        [Fact]
        public void Music_stops_when_the_person_signs_out_or_another_profile_or_server_takes_over()
        {
            var a = MusicLogic.SessionKey(Signed("p1"));
            Assert.False(MusicLogic.MustStop(a, MusicLogic.SessionKey(Signed("p1"))));          // nothing changed (a new token, an accent...)
            Assert.False(MusicLogic.MustStop(a, MusicLogic.SessionKey(Signed("p1", "https://TACHYON.example/"))));   // the same server written differently
            Assert.True(MusicLogic.MustStop(a, MusicLogic.SessionKey(Signed("p2"))));           // switched profile
            Assert.True(MusicLogic.MustStop(a, MusicLogic.SessionKey(Signed("p1", "https://other.example"))));
            Assert.True(MusicLogic.MustStop(a, MusicLogic.SessionKey(new AppSettings { ServerUrl = "https://tachyon.example" })));   // signed out (no token)
            Assert.True(MusicLogic.MustStop(a, MusicLogic.SessionKey(null)));
            Assert.False(MusicLogic.MustStop(null, a));   // signing in starts nothing to stop
        }

        [Fact]
        public void A_sign_in_with_no_chosen_profile_counts_as_the_first_profile()
        {
            Assert.Equal(MusicLogic.SessionKey(Signed("p1")), MusicLogic.SessionKey(Signed(null)));
        }
    }
}
