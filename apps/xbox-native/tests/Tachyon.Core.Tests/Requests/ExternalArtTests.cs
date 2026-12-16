using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class ExternalArtTests
    {
        const string Server = "http://srv:8790";

        [Fact]
        public void The_servers_pictures_get_the_token_and_size()
        {
            Assert.Equal("http://srv:8790/api/v1/art/x?w=400&token=tok", ExternalArt.Url(Server, "/api/v1/art/x", "tok", 400));
            Assert.Equal("http://srv:8790/api/v1/art/x?w=400&token=tok", ExternalArt.Url(Server, "http://srv:8790/api/v1/art/x", "tok", 400));
        }

        [Fact]
        public void Another_hosts_pictures_never_get_the_token()
        {
            var tmdb = "https://image.tmdb.org/t/p/w500/abc.jpg";
            Assert.Equal(tmdb, ExternalArt.Url(Server, tmdb, "tok", 400));
            Assert.Equal("http://srv:9999/a.jpg", ExternalArt.Url(Server, "http://srv:9999/a.jpg", "tok", 400)); // same host, other port
        }

        [Fact]
        public void Nothing_in_nothing_out()
        {
            Assert.Null(ExternalArt.Url(Server, null, "tok", 400));
            Assert.Null(ExternalArt.Url(Server, " ", "tok", 400));
        }
    }
}
