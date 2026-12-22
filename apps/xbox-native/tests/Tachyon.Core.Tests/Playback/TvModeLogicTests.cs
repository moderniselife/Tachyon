using System.Collections.Generic;
using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    public class TvModeLogicTests
    {
        static readonly List<TvOffer> Tv = new List<TvOffer>
        {
            new TvOffer { Width = 1920, Hz = 59.94, Hdr10 = false },
            new TvOffer { Width = 3840, Hz = 23.98, Hdr10 = true },
            new TvOffer { Width = 3840, Hz = 119.88, Hdr10 = true },
            new TvOffer { Width = 3840, Hz = 59.94, Hdr10 = false },
            new TvOffer { Width = 3840, Hz = 59.94, Hdr10 = true },
        };

        [Fact]
        public void A_4k_hdr_film_gets_the_60_hz_4k_hdr_mode() => Assert.Equal(4, TvModeLogic.Pick(Tv, TvModeLogic.Want("direct", "hdr10", 2160)));

        [Fact]
        public void A_tv_without_hdr_has_no_mode_for_it() =>
            Assert.Equal(-1, TvModeLogic.Pick(new List<TvOffer> { Tv[0], Tv[3] }, TvModeLogic.Want("remux", "dv", 2160)));

        [Theory]
        [InlineData("transcode", "hdr10", 2160, false, false)]   // the server has already made it HD without HDR
        [InlineData("remux", "dv", 2160, true, true)]
        [InlineData("direct", null, 2160, true, false)]
        [InlineData("direct", "hlg", 1080, false, false)]
        [InlineData("direct", null, null, false, false)]
        public void What_a_title_wants(string method, string hdr, int? height, bool uhd, bool wantsHdr)
        {
            var w = TvModeLogic.Want(method, hdr, height);
            Assert.Equal(uhd, w.Uhd);
            Assert.Equal(wantsHdr, w.Hdr);
        }
    }
}
