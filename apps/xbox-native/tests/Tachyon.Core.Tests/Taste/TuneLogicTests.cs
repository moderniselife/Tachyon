using System.Collections.Generic;
using System.Linq;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class TuneLogicTests
    {
        [Fact]
        public void GenresCycleLoveAvoidNeither()
        {
            var loved = TuneLogic.Cycle(new GenrePicks(), "family");
            Assert.Equal(new[] { "family" }, loved.Love);
            var avoided = TuneLogic.Cycle(loved, "family");
            Assert.Empty(avoided.Love);
            Assert.Equal(new[] { "family" }, avoided.Avoid);
            Assert.Empty(TuneLogic.Cycle(avoided, "family").Avoid);
        }

        [Fact]
        public void AnsweredAndQueuedCardsDontComeBack()
        {
            var queue = new List<TuneCard> { new TuneCard { Id = "1" } };
            TuneLogic.Merge(queue, new[] { "1", "2", "3" }.Select(i => new TuneCard { Id = i }), new HashSet<string> { "2" });
            Assert.Equal(new[] { "1", "3" }, queue.Select(c => c.Id));
        }
    }
}
