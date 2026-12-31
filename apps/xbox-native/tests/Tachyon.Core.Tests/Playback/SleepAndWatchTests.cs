using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    public class SleepAndWatchTests
    {
        [Fact]
        public void TimerOffNeverFires()
        {
            long t = 0;
            var s = new SleepTimer(() => t);
            t += 10 * 3600000L;
            Assert.False(s.Due); Assert.False(s.StopsAtEnd); Assert.Null(s.Label);
        }

        [Fact]
        public void ATimedChoiceFiresAfterItsMinutes()
        {
            long t = 1000;
            var s = new SleepTimer(() => t);
            s.Set(SleepChoice.Min15);
            t += 14 * 60000L;
            Assert.False(s.Due);
            Assert.Equal(1, s.MinutesLeft);
            t += 60000;
            Assert.True(s.Due); Assert.True(s.StopsAtEnd);
        }

        [Fact]
        public void AfterThisEpisodeOnlyStopsAtTheEnd()
        {
            long t = 0;
            var s = new SleepTimer(() => t);
            s.Set(SleepChoice.EndOfItem);
            t += 5 * 3600000L;
            Assert.False(s.Due); Assert.True(s.StopsAtEnd);
            s.Clear();
            Assert.False(s.StopsAtEnd);
        }

        [Fact]
        public void PickingAgainRestartsTheClock()
        {
            long t = 0;
            var s = new SleepTimer(() => t);
            s.Set(SleepChoice.Min30); t += 29 * 60000L;
            s.Set(SleepChoice.Min30); t += 2 * 60000L;
            Assert.False(s.Due);
        }

        [Fact]
        public void LabelsAreTheSameInEveryApp()
        {
            Assert.Equal("When it ends", SleepChoices.Label(SleepChoice.EndOfItem, true));
            Assert.Equal("After this episode", SleepChoices.Label(SleepChoice.EndOfItem));
            Assert.Equal("45 minutes", SleepChoices.Label(SleepChoice.Min45));
            Assert.Equal("Sleep timer ended. Playback paused.", SleepChoices.Ended);
        }

        [Fact]
        public void AsksAfterTheChosenNumberOfAutoplays()
        {
            var w = new StillWatching { Limit = 3 };
            for (var i = 0; i < 3; i++) { Assert.False(w.ShouldAsk); w.AutoplayStarted(); }
            Assert.True(w.ShouldAsk);
        }

        [Fact]
        public void AnInteractionStartsTheCountAgain()
        {
            var w = new StillWatching { Limit = 2 };
            w.AutoplayStarted(); w.AutoplayStarted();
            Assert.True(w.ShouldAsk);
            w.Interact();
            Assert.False(w.ShouldAsk); Assert.Equal(0, w.Autoplayed);
        }

        [Fact]
        public void OffNeverAsks()
        {
            var w = new StillWatching { Enabled = false, Limit = 2 };
            for (var i = 0; i < 20; i++) w.AutoplayStarted();
            Assert.False(w.ShouldAsk);
        }

        [Fact]
        public void TheNumberIsOneOfTheChoices()
        {
            Assert.Equal(new[] { 2, 3, 4, 5, 6, 8, 10, 12 }, StillWatching.Choices);
            Assert.Equal(3, StillWatching.Valid(7));
            Assert.Equal(8, StillWatching.Valid(8));
        }

        [Fact]
        public void TheChoicesAreKeptOnTheDevice()
        {
            var store = new SessionStore(new MemoryKeyValueStore(), new MemoryKeyValueStore());
            Assert.True(store.Current.AskStillWatching);
            Assert.Equal(3, store.Current.StillWatchingEpisodes);
            store.SetAskStillWatching(false); store.SetStillWatchingEpisodes(10);
            Assert.False(store.Current.AskStillWatching);
            Assert.Equal(10, store.Current.StillWatchingEpisodes);
            store.SetStillWatchingEpisodes(7);
            Assert.Equal(3, store.Current.StillWatchingEpisodes);
        }
    }
}
