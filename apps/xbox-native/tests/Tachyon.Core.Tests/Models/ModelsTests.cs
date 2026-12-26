using System.Linq;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class ModelsTests
    {
        [Fact]
        public void Home_decodes_and_ignores_unknown_fields()
        {
            var home = TachyonJson.Deserialize<HomeData>(Fixture.Read("home.json"));
            Assert.Equal("One Piece", home.Hero.Title);
            Assert.Equal("E1092", home.Hero.Next.Code);
            Assert.Equal(360000L, home.Hero.Next.PositionMs);
            Assert.True(home.Hero.Next.IsEpisode);
            Assert.Equal(2, home.Rows.Count);
            Assert.True(home.Rows[0].Landscape);
            Assert.False(home.Rows[1].Landscape);
            Assert.Equal("binge-ready", home.Rows[1].Items[0].Badge);
            Assert.False(home.Rows[1].Items[0].IsEpisode); // someFutureField is ignored
            Assert.Null(home.Rows[1].Items[0].Progress);
            Assert.Equal("#E8DCC4", home.Rows[0].Items[0].Art.Bg);
            Assert.Empty(home.Charts);
            Assert.Empty(home.About);
            Assert.Null(home.Moods);
            Assert.Null(home.Band);
        }

        [Fact]
        public void Art_reads_the_backdrop_focus_and_older_servers_without_one()
        {
            var with = TachyonJson.Deserialize<Art>("{\"backdrop\":\"/api/v1/art/b\",\"bg\":\"#111111\",\"ink\":\"#EEEEEE\",\"backdropFocus\":{\"x\":0.703,\"y\":0.324}}");
            Assert.Equal(0.703, with.BackdropFocus.X, 3);
            Assert.Equal(0.324, with.BackdropFocus.Y, 3);
            Assert.Null(TachyonJson.Deserialize<Art>("{\"backdrop\":\"/api/v1/art/b\"}").BackdropFocus);
        }

        [Fact]
        public void Missing_and_null_fields_keep_their_defaults()
        {
            var home = TachyonJson.Deserialize<HomeData>(Fixture.Read("home_future.json"));
            Assert.Null(home.Hero);
            var plain = home.Rows[0].Items[0];
            Assert.Equal("movie", plain.Kind);
            Assert.NotNull(plain.Art); // "art": null
            Assert.Equal("#1A1E2A", plain.Art.Bg);
            Assert.True(plain.Playable);
            Assert.Equal("poster", home.Rows[0].Style);
            var ep = home.Rows[0].Items[1];
            Assert.Equal(8.5, ep.Rating);
            Assert.Equal("Directed by A · Guest starring G1, G2", ep.Credits.Line);
            Assert.Equal("Because you liked it", ep.Reason);
        }

        [Fact]
        public void Home_extras_decode()
        {
            var home = TachyonJson.Deserialize<HomeData>(Fixture.Read("home_future.json"));
            Assert.Equal("tv", home.Charts[0].Items[0].MediaType);
            Assert.Equal("mine", home.Charts[0].Items[0].Requested);
            Assert.Equal("84 min", home.About["mix"].Tags["x1"]);
            Assert.Equal("R", home.About["mix"].Requests[0].Title);
            Assert.Equal("#25262C", home.Moods.Tiles[0].Color);
            Assert.Equal("8 episodes", home.Band.Details["b1"]);
        }

        [Fact]
        public void Dictionary_keys_keep_their_case_when_written_back()
        {
            var home = TachyonJson.Deserialize<HomeData>(Fixture.Read("home_future.json"));
            home.About["Mixed-Case:Id"] = new RowAbout();
            Assert.Contains("\"Mixed-Case:Id\"", TachyonJson.Serialize(home));
        }

        [Fact]
        public void Login_decodes()
        {
            var r = TachyonJson.Deserialize<LoginResponse>(Fixture.Read("login.json"));
            Assert.Equal("tok.abc", r.Token);
            Assert.True(r.User.Admin);
            Assert.Equal(new[] { "Joe", "Kid" }, r.Profiles.Select(p => p.Name));
            Assert.False(r.Profiles[0].HasPin);
            Assert.False(r.Profiles[0].IsDefault);
        }

        [Fact]
        public void Profile_login_reads_pins_and_ratings()
        {
            var r = TachyonJson.Deserialize<LoginResponse>(Fixture.Read("profile_login.json"));
            Assert.True(r.Profiles[0].HasPin);
            Assert.Null(r.Profiles[0].MaxRating);
            Assert.Equal("PG", r.Profiles[1].MaxRating);
        }

        [Fact]
        public void Title_detail_and_page_decode()
        {
            var d = TachyonJson.Deserialize<TitleDetail>(Fixture.Read("detail.json"));
            Assert.Equal(20, d.SeasonCount);
            Assert.Single(d.Seasons);
            Assert.Equal(1, d.Seasons[0].Number);
            Assert.Equal(new[] { "Anime", "Adventure" }, d.Genres);
            Assert.Empty(d.Versions);
            Assert.NotNull(d.Facts); // older servers send no facts
            Assert.Null(d.Ratings);
            var p = TachyonJson.Deserialize<Page<TitleCard>>(Fixture.Read("page.json"));
            Assert.Equal("c2", p.NextCursor);
            Assert.Single(p.Items);
        }

        [Fact]
        public void Status_handles_nulls()
        {
            var s = TachyonJson.Deserialize<ServerStatus>(Fixture.Read("status.json"));
            Assert.Equal(42, s.Sources.Single().LatencyMs);
            Assert.Equal(140L, s.MedianStartMs);
            Assert.Null(s.IndexedFiles);
        }

        [Fact]
        public void Preferences_default_to_off()
        {
            var p = TachyonJson.Deserialize<Preferences>(Fixture.Read("preferences.json"));
            Assert.Equal("fr", p.SubtitleLanguage);
            Assert.False(p.AutoSubtitles);
            Assert.False(p.NoKids);
        }

        [Fact]
        public void Ratings_line_lists_what_the_server_has()
        {
            var r = new ExternalRatings { Tmdb = 8.43, RottenTomatoes = 92, Imdb = 8.7 };
            Assert.Equal("TMDB 8.4 · Rotten Tomatoes 92% · IMDb 8.7", r.Line);
            Assert.Equal("", new ExternalRatings().Line);
        }

        [Fact]
        public void An_empty_credits_line_is_empty()
        {
            Assert.Equal("", new EpisodeCredits().Line);
        }

        [Fact]
        public void Models_written_out_use_camelCase_and_leave_nulls_out()
        {
            var text = TachyonJson.Serialize(new Credentials { Username = "a", Password = "b" });
            Assert.Equal("{\"username\":\"a\",\"password\":\"b\"}", text);
        }
    }
}
