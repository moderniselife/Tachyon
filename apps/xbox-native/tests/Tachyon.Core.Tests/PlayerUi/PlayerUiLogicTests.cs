using System;
using System.Collections.Generic;
using System.Linq;
using Tachyon.Core.Parties;
using Tachyon.Core.Playback;
using Tachyon.Core.PlayerUi;
using Xunit;
using PartyModel = Tachyon.Core.Parties.Party;

namespace Tachyon.Core.Tests.PlayerUi
{
    // Ported from the behaviour of apps/android ui/PlayerScreen.kt, ui/FindSubtitles.kt, LogicTest (SubtitleLogic) and apps/apple PlayerSpeed.
    public class PlayerUiLogicTests
    {
        [Theory]
        [InlineData(0, "0:00")]
        [InlineData(-5, "0:00")]
        [InlineData(5_000, "0:05")]
        [InlineData(65_000, "1:05")]
        [InlineData(3_723_000, "1:02:03")]
        public void ClockReadsLikeAPlayer(long ms, string text) => Assert.Equal(text, PlayerClock.Format(ms));

        [Fact]
        public void SpeedNames()
        {
            Assert.Equal("Normal", PlayerSpeed.Label(1.0));
            Assert.Equal("1.5×", PlayerSpeed.Label(1.5));
            Assert.Equal("0.75×", PlayerSpeed.Label(0.75));
            Assert.Equal("2×", PlayerSpeed.Label(2.0));
        }

        [Fact]
        public void ControlsHideAfterFourQuietSecondsWhilePlaying()
        {
            var c = new ControlsState();
            c.Poke(1_000);
            Assert.False(c.Tick(4_000, true, false));
            Assert.True(c.Visible);
            Assert.True(c.Tick(5_100, true, false));
            Assert.False(c.Visible);
            c.Poke(6_000);
            Assert.True(c.Visible);
        }

        [Fact]
        public void ControlsStayWhilePausedOrAMenuIsOpenAndCountFromTheEnd()
        {
            var c = new ControlsState();
            c.Poke(0);
            Assert.False(c.Tick(30_000, false, false));
            Assert.False(c.Tick(60_000, true, true));
            Assert.True(c.Visible);
            // playing again: the four seconds start from the last paused tick, not from the old poke
            Assert.False(c.Tick(63_000, true, false));
            Assert.True(c.Tick(64_500, true, false));
        }

        [Fact]
        public void ScrubbingAimsInTenSecondStepsAndJumpsWhenThePressesStop()
        {
            var s = new ScrubModel();
            Assert.Equal(110_000, s.Nudge(1, 100_000, 600_000, 0));
            Assert.Equal(120_000, s.Nudge(1, 100_000, 600_000, 200));
            Assert.False(s.ShouldCommit(500));
            Assert.True(s.ShouldCommit(900));
            Assert.Equal(120_000, s.Commit());
            Assert.Null(s.Pending);
            Assert.Null(s.Commit());
        }

        [Fact]
        public void AFastRunOfPressesGoesInThirtySecondSteps()
        {
            var s = new ScrubModel();
            long at = 0, t = 0;
            for (var i = 0; i < ScrubModel.FastAfterPresses - 1; i++) at = s.Nudge(1, 0, 3_600_000, t += 100);
            Assert.Equal(50_000, at);
            Assert.Equal(80_000, s.Nudge(1, 0, 3_600_000, t += 100));
        }

        [Fact]
        public void ScrubbingStopsAtTheEnds()
        {
            var s = new ScrubModel();
            Assert.Equal(0, s.Nudge(-1, 4_000, 100_000, 0));
            s.Cancel();
            Assert.Equal(100_000, s.Nudge(1, 95_000, 100_000, 10_000));
        }

        [Fact]
        public void TheKnobFollowsTheAimWhileAiming()
        {
            var s = new ScrubModel();
            Assert.Equal(0.25, s.Fraction(25_000, 100_000), 3);
            s.AimAt(75_000, 0);
            Assert.Equal(0.75, s.Fraction(25_000, 100_000), 3);
            Assert.Equal(50_000, ScrubModel.FromFraction(0.5, 100_000));
            Assert.Equal(100_000, ScrubModel.FromFraction(3, 100_000));
            Assert.Equal(0, ScrubModel.FromFraction(0.5, 0));
        }

        static PlayItem Ep(int season, int ep, string show = "show1") =>
            new PlayItem { Id = "e" + season + ep, Kind = "episode", ShowId = show, SeasonNumber = season, EpisodeNumber = ep };

        [Fact]
        public void NoNoteForTheNextEpisodeOrANewSeason()
        {
            Assert.Null(EpisodeNotes.Between(Ep(1, 6), Ep(1, 7)));
            Assert.Null(EpisodeNotes.Between(Ep(1, 10), Ep(2, 1)));
            Assert.Null(EpisodeNotes.Between(null, Ep(1, 1)));
            Assert.Null(EpisodeNotes.Between(Ep(1, 1, "a"), Ep(1, 5, "b")));
            Assert.Null(EpisodeNotes.Between(new PlayItem { Kind = "movie" }, Ep(1, 2)));
        }

        [Fact]
        public void ASkippedEpisodeIsSaid()
        {
            Assert.Equal("Episode 6 isn't available, so it was skipped. Now on S1E7.", EpisodeNotes.Between(Ep(1, 5), Ep(1, 7)));
            Assert.Equal("Episodes 6 to 7 aren't available, so they were skipped. Now on S1E8.", EpisodeNotes.Between(Ep(1, 5), Ep(1, 8)));
            Assert.Equal("Now on S3E4.", EpisodeNotes.Between(Ep(1, 5), Ep(3, 4)));
        }

        [Fact]
        public void RestartWords()
        {
            Assert.Equal("The server is being updated. As soon as it's back, this carries on from 1:05. No need to do anything.", RestartText.Body(65_000));
            Assert.Contains("Dune carries on from", RestartText.Body(1_000, "Dune"));
            Assert.Equal(12, RestartText.SecondsLeft(112, 100));
            Assert.Equal(0, RestartText.SecondsLeft(100, 112));
            Assert.Equal("Tachyon restarts for an update in 12 s. You'll carry on right where you are.", RestartText.Banner(12));
            Assert.Equal("Tachyon is restarting for an update. You'll carry on right where you are.", RestartText.Banner(0));
            Assert.Contains("isn't restarting", RestartText.SlowBody(65_000, "Dune"));
            Assert.Contains("1:05", RestartText.SlowBody(65_000, "Dune"));
        }

        [Fact]
        public void NextUpCard()
        {
            Assert.Equal("Next in 7", NextUpText.Heading(7, false));
            Assert.Equal("Next episode", NextUpText.Heading(0, false));
            Assert.Equal("Up next in queue", NextUpText.Heading(-1, true));
            Assert.Equal("S01 E02  Pilot", NextUpText.Name(new PlayItem { Code = "S01 E02", Title = "Pilot" }));
            Assert.Equal("Pilot", NextUpText.Name(new PlayItem { Title = "Pilot" }));
            Assert.Equal("", NextUpText.Name(null));
            Assert.Equal("Play next", NextUpText.PlayButton(true));
        }

        [Fact]
        public void HeadingsForEpisodesAndFilms()
        {
            var ep = new PlayItem { Kind = "episode", ShowTitle = "Severance", Title = "Hello, Ms. Cobel", Code = "S02 E03" };
            Assert.Equal("Severance", PlayerHeading.Heading(ep));
            Assert.Equal("S02 E03  Hello, Ms. Cobel", PlayerHeading.Subheading(ep));
            var film = new PlayItem { Kind = "movie", Title = "Dune" };
            Assert.Equal("Dune", PlayerHeading.Heading(film));
            Assert.Null(PlayerHeading.Subheading(film));
        }

        [Fact]
        public void PartyWords()
        {
            Assert.Equal("Watch together", PartyText.ChipLabel(null));
            var p = new PartyModel { Code = "ABC123", Title = "Dune", Members = new List<PartyMember> { new PartyMember { Name = "A", You = true, Host = true } } };
            Assert.Equal("Party ABC123", PartyText.ChipLabel(p));
            p.Members.Add(new PartyMember { Name = "B", Buffering = true });
            Assert.Equal("Together · 2", PartyText.ChipLabel(p));
            Assert.Equal("Code A B C 1 2 3", PartyText.SpokenCode("ABC123"));
            Assert.Equal("A (you) · started it", PartyText.MemberLine(p.Members[0]));
            Assert.Equal("B · loading", PartyText.MemberLine(p.Members[1]));
            Assert.Equal("Watch Dune with me on Tachyon: https://x/party/ABC123 (code ABC123)", PartyText.Invitation(p, "https://x/party/ABC123"));
        }

        [Fact]
        public void ChapterRowsMarkTheOnePlaying()
        {
            var ch = new List<Chapter> { new Chapter { StartMs = 0, Title = "Opening" }, new Chapter { StartMs = 125_000 }, new Chapter { StartMs = 3_700_000, Title = "End" } };
            var rows = MenuRows.Chapters(ch, 130_000);
            Assert.Equal(new[] { "Opening · 0:00", "Chapter 2 · 2:05", "End · 1:01:40" }, rows.Select(r => r.Label).ToArray());
            Assert.Equal(new[] { false, true, false }, rows.Select(r => r.Selected).ToArray());
            Assert.Equal("1", rows[1].Id);
        }

        [Fact]
        public void VersionRowsNameTheEditionOnlyWhenThereAreSeveral()
        {
            var a = new MediaVersion { FileId = "a", Label = "4K HDR10", Size = 58_200_000_000, Preferred = true };
            var b = new MediaVersion { FileId = "b", Label = "1080p", Size = 9_000_000_000 };
            var one = MenuRows.Versions(new List<MediaVersion> { a, b }, null);
            Assert.Equal("4K HDR10 · 58.2 GB", one[0].Label);
            Assert.True(one[0].Selected);
            Assert.False(one[1].Selected);
            var c = new MediaVersion { FileId = "c", Label = "4K", Size = 1_000_000_000, Edition = "Director's Cut" };
            var many = MenuRows.Versions(new List<MediaVersion> { a, c }, "c");
            Assert.StartsWith("Standard: ", many[0].Label);
            Assert.StartsWith("Director's Cut: ", many[1].Label);
            Assert.True(many[1].Selected);
        }

        [Fact]
        public void SpeedRows()
        {
            var rows = MenuRows.Speeds(new[] { 0.5, 1.0, 1.5 }, 1.5);
            Assert.Equal(new[] { "0.5×", "Normal", "1.5×" }, rows.Select(r => r.Label).ToArray());
            Assert.Equal("1.5", rows[2].Id);
            Assert.True(rows[2].Selected);
        }

        [Fact]
        public void SubtitleTimingRowsStayOpenAndResetOnlyWhenMoved()
        {
            var rows = MenuRows.TimingRows(0);
            Assert.Equal(2, rows.Count);
            Assert.All(rows, r => Assert.True(r.KeepOpen));
            Assert.Contains("now in sync", rows[0].Label);
            var moved = MenuRows.TimingRows(250);
            Assert.Equal(3, moved.Count);
            Assert.Contains("now 0.25 s later", moved[0].Label);
            Assert.Equal(MenuRows.SubtitleReset, moved[2].Id);
        }

        [Fact]
        public void FindSubtitlesLanguages()
        {
            Assert.Equal("fr", SubtitleFinderLogic.DefaultLanguage(" FR ", "de"));
            Assert.Equal("de", SubtitleFinderLogic.DefaultLanguage(null, "de-DE"));
            Assert.Equal("pt", SubtitleFinderLogic.DefaultLanguage("", "pt_BR"));
            Assert.Equal("en", SubtitleFinderLogic.DefaultLanguage(null, ""));
            Assert.Equal("en", SubtitleFinderLogic.DefaultLanguage(null, "x"));
            Assert.Equal("English", SubtitleFinderLogic.LanguageName("en"));
            Assert.Equal("PL", SubtitleFinderLogic.LanguageName("pl"));
            Assert.Equal("pl", SubtitleFinderLogic.Options("pl")[0].Key);
            Assert.Equal("en", SubtitleFinderLogic.Options("en")[0].Key);
        }

        [Fact]
        public void FindSubtitlesResultLines()
        {
            var h = new SubtitleHit { Release = "  Movie.2020.BluRay  ", Downloads = 12_400, Fps = 23.976, Trusted = true, AiTranslated = true };
            Assert.Equal("Movie.2020.BluRay", SubtitleFinderLogic.Title(h));
            Assert.Equal("12,400 downloads · 23.976 fps", SubtitleFinderLogic.Meta(h));
            Assert.Equal(new[] { "Trusted uploader", "AI translated" }, SubtitleFinderLogic.Badges(h).ToArray());
            Assert.Equal("1 download", SubtitleFinderLogic.Meta(new SubtitleHit { Downloads = 1 }));
            Assert.Equal("5 downloads · 25 fps", SubtitleFinderLogic.Meta(new SubtitleHit { Downloads = 5, Fps = 25.0 }));
            Assert.Equal("Unnamed release", SubtitleFinderLogic.Title(new SubtitleHit()));
        }

        [Fact]
        public void TheDownloadedTrackIsTheNewestOpenSubtitlesOne()
        {
            var after = new List<SubtitleTrack>
            {
                new SubtitleTrack { Index = 2, Title = "English" },
                new SubtitleTrack { Index = 2000, Title = "OS Movie" },
                new SubtitleTrack { Index = 2001, Title = "OS Movie 2" },
                new SubtitleTrack { Index = 2002, Title = "Other" },
            };
            Assert.Equal(2001, SubtitleFinderLogic.PickDownloaded(new[] { 2, 2000 }, after).Index);
            Assert.Null(SubtitleFinderLogic.PickDownloaded(new[] { 2, 2000, 2001 }, after));
        }

        [Fact]
        public void SearchErrorsAreInPlainWords()
        {
            Assert.Equal("The server says wait.", SubtitleFinderLogic.ErrorMessage(new PlaybackApiException(503, "limit", "The server says wait.")));
            Assert.Equal("Subtitle search is not set up on this server.", SubtitleFinderLogic.ErrorMessage(new PlaybackApiException(404, "x", "no")));
            Assert.Equal("boom", SubtitleFinderLogic.ErrorMessage(new Exception("boom")));
            Assert.Equal("Something went wrong.", SubtitleFinderLogic.ErrorMessage(new Exception("")));
        }
    
        [Fact]
        public void A_prompt_is_alone_and_focused_only_when_nothing_else_is_up()
        {
            Assert.True(PromptFocus.ShowsAlone(false, false, false, true, false));   // Skip intro
            Assert.True(PromptFocus.ShowsAlone(false, false, false, false, true));   // Next episode
            Assert.False(PromptFocus.ShowsAlone(true, false, false, true, true));    // the controls are up: no stealing
            Assert.False(PromptFocus.ShowsAlone(false, true, false, true, true));    // a menu is open
            Assert.False(PromptFocus.ShowsAlone(false, false, true, true, true));    // error or restart screen
            Assert.False(PromptFocus.ShowsAlone(false, false, false, false, false)); // no prompt
        }

        [Fact]
        public void A_conversion_is_told_once_and_joins_the_skipped_episodes_note()
        {
            var n = new StartNotes();
            Assert.Equal("Converting A.", n.For(null, "Converting A."));
            Assert.Null(n.For(null, "Converting A."));           // the next episode, or another audio track
            Assert.Equal("Now on S1E7.", n.For("Now on S1E7.", "Converting A."));
            Assert.Equal("Now on S1E8. Converting B.", n.For("Now on S1E8.", "Converting B."));
            Assert.Null(n.For(null, null));
        }
    }
}
