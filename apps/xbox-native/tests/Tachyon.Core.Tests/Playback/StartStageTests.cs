using Newtonsoft.Json;
using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    public class StartStageTests
    {
        [Fact]
        public void SaysTheStepAndTheLabel()
        {
            var s = new StartStage { Stage = 2, Steps = 3, Label = "Fetching the first part" };
            Assert.Equal("Step 2 of 3 \u00b7 Fetching the first part", s.Line());
        }

        [Fact]
        public void SaysNothingWithoutUsableWords()
        {
            Assert.Null(new StartStage().Line());
            Assert.Null(new StartStage { Stage = 4, Steps = 3, Label = "x" }.Line());
            Assert.Null(new StartStage { Stage = 1, Steps = 3, Label = " " }.Line());
        }

        [Fact]
        public void ReadsTheServersAnswer()
        {
            var s = JsonConvert.DeserializeObject<StartStage>("{\"stage\":1,\"steps\":3,\"label\":\"Contacting storage\",\"ready\":false,\"more\":1}");
            Assert.Equal("Step 1 of 3 \u00b7 Contacting storage", s.Line());
            Assert.False(s.Ready);
        }
    }
}
