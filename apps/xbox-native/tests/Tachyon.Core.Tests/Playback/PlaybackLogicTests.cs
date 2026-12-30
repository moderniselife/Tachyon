using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    // Ported from apps/android LogicTest / LogicV2Test (markers, trickplay, chapters, resume) and apps/apple PlaybackExtras tests.
    public class PlaybackLogicTests
    {
        static readonly Markers M = new Markers { IntroStartMs = 30_000, IntroEndMs = 95_000, CreditsStartMs = 1_420_000 };

        [Fact]
        public void ResumeIgnoresTinyLeftoversAndTheLastSeconds()
        {
            Assert.Equal(0, PlaybackLogic.ResumeAt(4_000, 100_000));
            Assert.Equal(0, PlaybackLogic.ResumeAt(90_000, 100_000));
            Assert.Equal(50_000, PlaybackLogic.ResumeAt(50_000, 100_000));
            Assert.Equal(50_000, PlaybackLogic.ResumeAt(50_000, null));
        }

        [Fact]
        public void SeekStaysInsideTheItem()
        {
            Assert.Equal(0, PlaybackLogic.Seek(5_000, -10_000, 100_000));
            Assert.Equal(100_000, PlaybackLogic.Seek(95_000, 30_000, 100_000));
            Assert.Equal(40_000, PlaybackLogic.Seek(10_000, 30_000, 0));
        }

        [Fact]
        public void IntroWindowEndsASecondEarly()
        {
            Assert.False(MarkerLogic.IntroActive(M, 29_999));
            Assert.True(MarkerLogic.IntroActive(M, 30_000));
            Assert.True(MarkerLogic.IntroActive(M, 93_999));
            Assert.False(MarkerLogic.IntroActive(M, 94_000));
            Assert.False(MarkerLogic.IntroActive(null, 40_000));
            Assert.False(MarkerLogic.IntroActive(new Markers { IntroStartMs = 5 }, 10));
        }

        [Fact]
        public void ACreditsMarkerFarFromTheEndIsIgnored()
        {
            // South Park S28E04: 22:18 long, a marker at 15:41 (an act break) put the Next card up mid-episode
            var bad = new Markers { CreditsStartMs = 941_232 };
            Assert.False(MarkerLogic.CreditsActive(bad, 1_000_000, 1_338_048));
            Assert.False(MarkerLogic.PromptNext(bad, 1_000_000, 1_338_048, true));
            Assert.True(MarkerLogic.PromptNext(bad, 1_325_000, 1_338_048, true));
            Assert.True(MarkerLogic.CreditsActive(new Markers { CreditsStartMs = 1_290_000 }, 1_300_000, 1_338_048));
            Assert.True(MarkerLogic.CreditsPlausible(6_480_000, 7_200_000));
            Assert.False(MarkerLogic.CreditsPlausible(3_600_000, 7_200_000));
            Assert.True(MarkerLogic.CreditsPlausible(5_000_000, 6_000_000)); // a 16 minute film roll
            Assert.False(MarkerLogic.CreditsPlausible(900_000, 2_955_000));
            Assert.True(MarkerLogic.CreditsPlausible(2_220_000, 2_700_000));
            Assert.False(MarkerLogic.CreditsPlausible(1_900_000, 2_700_000));
            Assert.True(MarkerLogic.CreditsPlausible(540_000, 600_000));
            Assert.False(MarkerLogic.CreditsPlausible(300_000, 600_000));
            Assert.True(MarkerLogic.CreditsPlausible(5, 0));
        }

        [Fact]
        public void CreditsAndTheNextCard()
        {
            Assert.True(MarkerLogic.CreditsActive(M, 1_420_000, 1_500_000));
            Assert.False(MarkerLogic.CreditsActive(M, 1_499_600, 1_500_000));
            Assert.Equal(1_499_900, MarkerLogic.CreditsSkipTarget(1_500_000));
            Assert.Null(MarkerLogic.CreditsSkipTarget(0));
            Assert.True(MarkerLogic.PromptNext(M, 1_430_000, 1_500_000, true));
            Assert.False(MarkerLogic.PromptNext(M, 1_430_000, 1_500_000, false));
            Assert.True(MarkerLogic.PromptNext(null, 1_485_000, 1_500_000, true));
            Assert.False(MarkerLogic.PromptNext(null, 1_000_000, 1_500_000, true));
        }

        [Fact]
        public void TheSkipButtonFollowsThePosition()
        {
            Assert.Equal(SkipKind.None, MarkerLogic.ActionAt(M, 10_000, 1_500_000, true).Kind);
            var intro = MarkerLogic.ActionAt(M, 40_000, 1_500_000, true);
            Assert.Equal(SkipKind.SkipIntro, intro.Kind);
            Assert.Equal(95_000, intro.ToMs);
            Assert.Equal("Skip Intro", intro.Label);
            Assert.Equal(SkipKind.NextEpisode, MarkerLogic.ActionAt(M, 1_430_000, 1_500_000, true).Kind);
            var credits = MarkerLogic.ActionAt(M, 1_430_000, 1_500_000, false);
            Assert.Equal(SkipKind.SkipCredits, credits.Kind);
            Assert.Equal(1_499_900, credits.ToMs);
            Assert.Equal(SkipKind.NextEpisode, MarkerLogic.ActionAt(null, 1_490_000, 1_500_000, true).Kind);
            Assert.True(MarkerLogic.ActionAt(null, 1_490_000, 1_500_000, false).IsNone);
        }

        static readonly TrickplayManifest T = new TrickplayManifest { IntervalMs = 10_000, TileWidth = 160, TileHeight = 90, Columns = 10, Rows = 10, ThumbCount = 150, SheetCount = 2, SheetUrl = "/api/v1/titles/e2/trickplay/{n}.jpg" };

        [Fact]
        public void TrickplayFindsTheTile()
        {
            Assert.Equal(new TrickTile(0, 0, 0, 160, 90), TrickplayLogic.Tile(T, 0).Value);
            Assert.Equal(new TrickTile(0, 160, 0, 160, 90), TrickplayLogic.Tile(T, 10_000).Value);
            Assert.Equal(new TrickTile(0, 0, 90, 160, 90), TrickplayLogic.Tile(T, 100_000).Value);
            Assert.Equal(new TrickTile(1, 0, 0, 160, 90), TrickplayLogic.Tile(T, 1_000_000).Value);
            Assert.Equal(new TrickTile(1, 160 * 9, 90 * 4, 160, 90), TrickplayLogic.Tile(T, 99_999_999).Value);   // clamps to the last thumbnail (149)
            Assert.Equal(new TrickTile(0, 0, 0, 160, 90), TrickplayLogic.Tile(T, -5).Value);
            Assert.Null(TrickplayLogic.Tile(new TrickplayManifest(), 1000));
            Assert.Null(TrickplayLogic.Tile(null, 1000));
            Assert.Equal("/api/v1/titles/e2/trickplay/1.jpg", TrickplayLogic.SheetUrl(T, 1));
        }

        [Fact]
        public void ChaptersAreFoundNamedAndTicked()
        {
            var ch = new[] { new Chapter { StartMs = 0, Title = "Opening" }, new Chapter { StartMs = 312_000, Title = "" }, new Chapter { StartMs = 845_000, Title = " Credits " } };
            Assert.Equal(-1, ChapterLogic.At(new Chapter[0], 10));
            Assert.Equal(0, ChapterLogic.At(ch, 311_999));
            Assert.Equal(1, ChapterLogic.At(ch, 312_000));
            Assert.Equal("Chapter 2", ChapterLogic.Name(ch[1], 1));
            Assert.Equal("Credits", ChapterLogic.Name(ch[2], 2));
            Assert.Equal("Chapter 2", ChapterLogic.LabelAt(ch, 400_000));
            Assert.Null(ChapterLogic.LabelAt(new Chapter[0], 400_000));
            var ticks = ChapterLogic.Ticks(ch, 1_500_000);
            Assert.Equal(2, ticks.Count);
            Assert.Equal(312_000.0 / 1_500_000, ticks[0], 6);
            Assert.Empty(ChapterLogic.Ticks(ch, 0));
        }
    }

    public class MediaUrlTests
    {
        [Fact]
        public void RelativeAddressesGetTheServerAndTheToken()
        {
            Assert.Equal("http://tachyon.lan:8790/api/v1/stream/s1?token=abc%2B1", MediaUrls.Absolute("/api/v1/stream/s1", "http://tachyon.lan:8790/", "abc+1"));
            Assert.Equal("http://tachyon.lan:8790/api/v1/x?a=1&token=t", MediaUrls.Absolute("/api/v1/x?a=1", "http://tachyon.lan:8790", "t"));
            Assert.Equal("http://tachyon.lan:8790/api/v1/x?token=own", MediaUrls.Absolute("/api/v1/x?token=own", "http://tachyon.lan:8790", "t"));
            Assert.Equal("https://other.example/a.vtt", MediaUrls.Absolute("https://other.example/a.vtt", "http://tachyon.lan:8790"));
        }

        [Fact]
        public async System.Threading.Tasks.Task SubtitleDownloadsSendTheSignInOnlyToTheOwnServer()
        {
            var h = new StubHandler().Json("\"a\"").Json("\"b\"");
            var api = Make.Api(h);
            await api.PlaybackGetTextAsync("http://srv:8790/api/v1/sub/1.vtt");
            await api.PlaybackGetTextAsync("https://other.example/sub.vtt");
            Assert.Equal("Bearer tok", h.Requests[0].Header("Authorization"));
            Assert.Null(h.Requests[1].Header("Authorization"));
            Assert.Null(h.Requests[1].Header("X-Tachyon-Profile"));
        }

        [Fact]
        public void TheTokenGoesOnlyToTheOwnServer()
        {
            const string o = "http://tachyon.lan:8790";
            Assert.Equal("http://tachyon.lan:8790/a.vtt?token=t", MediaUrls.Absolute("http://tachyon.lan:8790/a.vtt", o, "t"));
            Assert.Equal("http://TACHYON.lan:8790/a.vtt?token=t", MediaUrls.Absolute("http://TACHYON.lan:8790/a.vtt", o, "t").Replace("tachyon.lan", "TACHYON.lan"));
            Assert.DoesNotContain("token", MediaUrls.Absolute("https://other.example/a.vtt", o, "t"));
            Assert.DoesNotContain("token", MediaUrls.Absolute("http://tachyon.lan:9999/a.vtt", o, "t"));
            Assert.DoesNotContain("token", MediaUrls.Absolute("http://tachyon.lan/a.vtt", o, "t"));
            Assert.DoesNotContain("token", MediaUrls.Absolute("https://tachyon.lan:8790/a.vtt", "http://tachyon.lan:8790", null));
            Assert.True(MediaUrls.IsOwnServer("http://tachyon.lan:8790/x", o));
            Assert.False(MediaUrls.IsOwnServer("http://evil.example/x", o));
            Assert.False(MediaUrls.IsOwnServer("http://tachyon.lan:1/x", o));
            Assert.False(MediaUrls.IsOwnServer("/relative", o));
        }

        [Fact]
        public void HlsIsCredentialedByItsSessionDirectNeedsTheToken()
        {
            var hls = new PlaySession { Method = "transcode", HlsUrl = "/api/v1/hls/s2/master.m3u8", Url = "/api/v1/hls/s2/master.m3u8" };
            Assert.Equal("http://h/api/v1/hls/s2/master.m3u8", MediaUrls.Source(hls, "http://h", "tok"));
            var direct = new PlaySession { Url = "/api/v1/stream/s1", Container = "mp4" };
            Assert.Equal("http://h/api/v1/stream/s1?token=tok", MediaUrls.Source(direct, "http://h", "tok"));
        }

        [Fact]
        public void ThePlannerRefusesContainersTheConsoleCannotOpen()
        {
            var ok = PlaybackPlanner.Plan(new PlaySession { Url = "/api/v1/stream/s1", Container = "mkv" }, "http://h", "t");
            Assert.True(ok.Ok);
            Assert.False(ok.IsHls);
            var bad = PlaybackPlanner.Plan(new PlaySession { Url = "/api/v1/stream/s1", Container = "avi" }, "http://h", "t");
            Assert.False(bad.Ok);
            Assert.Contains("AVI", bad.Unsupported);
            var hls = PlaybackPlanner.Plan(new PlaySession { Container = "avi", Method = "remux", HlsUrl = "/api/v1/hls/a/master.m3u8" }, "http://h", "t");
            Assert.True(hls.Ok);
            Assert.True(hls.IsHls);
        }

        [Fact]
        public void LoudTitlesAreTurnedDownQuietOnesStayAtFullVolume()
        {
            Assert.Equal(1.0, LoudnessLogic.Volume(null, true));
            Assert.Equal(1.0, LoudnessLogic.Volume(new Loudness { GainDb = 4 }, true));   // a player cannot go above 1
            Assert.Equal(1.0, LoudnessLogic.Volume(new Loudness { GainDb = 0 }, true));
            Assert.Equal(0.5, LoudnessLogic.Volume(new Loudness { GainDb = -6.0206 }, true), 3);
            Assert.Equal(0.05, LoudnessLogic.Volume(new Loudness { GainDb = -60 }, true), 3);
        }

        [Fact]
        public void EvenOutVolumeOffLeavesTheVolumeAlone()
        {
            Assert.Equal(1.0, LoudnessLogic.Volume(new Loudness { GainDb = -10 }, false));
        }

        [Fact]
        public void ThreeEpisodesInARowDoNotMakeTheVolumeDrift()
        {
            // Every episode opens a new MediaPlayer whose volume comes from that episode's gain alone.
            var gains = new[] { -6.0206, 0.0, -6.0206 };
            var seen = new double[3];
            for (int i = 0; i < 3; i++) seen[i] = LoudnessLogic.Volume(new Loudness { GainDb = gains[i] }, true);
            Assert.Equal(0.5, seen[0], 3);
            Assert.Equal(1.0, seen[1]);
            Assert.Equal(seen[0], seen[2], 6);
        }
    }
}
