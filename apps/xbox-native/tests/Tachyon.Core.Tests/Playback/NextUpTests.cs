using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    public class NextUpTests
    {
        static PlaySession SessionWithNext(string nextId) =>
            new PlaySession { Id = "s1", Next = nextId == null ? null : new PlayItem { Id = nextId } };

        [Fact]
        public void KnowsTheSuggestedEpisodeFromTheSession()
        {
            var n = new NextUp();
            Assert.False(n.Has(null));
            n.Capture(SessionWithNext("ep2"));
            Assert.True(n.Has(null));
            Assert.Equal("ep2", n.Item.Id);
        }

        [Fact]
        public void StillKnowsItAfterTheItemEndsUntilSomethingReplacesIt()
        {
            var n = new NextUp();
            n.Capture(SessionWithNext("ep2"));
            // the engine drops its session at the end of the item; it does not touch NextUp then
            Assert.True(n.Has(null));
            Assert.Equal("ep2", n.Item.Id);
            n.Capture(SessionWithNext("ep3"));
            Assert.Equal("ep3", n.Item.Id);
            n.Capture(SessionWithNext(null));
            Assert.False(n.Has(null));
        }

        [Fact]
        public void ClearForgetsItAndAQueueAlwaysHasANext()
        {
            var n = new NextUp();
            n.Capture(SessionWithNext("ep2"));
            n.Clear();
            Assert.False(n.Has(null));
            Assert.True(n.Has("queue-1"));
            n.Capture(null);
            Assert.Null(n.Item);
        }
    }
}
