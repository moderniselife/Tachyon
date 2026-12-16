using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class UrlsTests
    {
        [Theory]
        [InlineData("192.168.1.5", "http://192.168.1.5:8790")]
        [InlineData("  192.168.1.5/  ", "http://192.168.1.5:8790")]
        [InlineData("http://tachyon.local:9000/api", "http://tachyon.local:9000")]
        [InlineData("https://media.example.com/", "https://media.example.com")]
        [InlineData("https://media.example.com:8443", "https://media.example.com:8443")]
        [InlineData("http://host", "http://host:8790")]
        [InlineData("HTTP://Host:80", "http://host:80")]
        public void Normalizes_a_server_address(string input, string expected)
        {
            Assert.Equal(expected, Urls.NormalizeServer(input));
        }

        [Theory]
        [InlineData("")]
        [InlineData("   ")]
        [InlineData(null)]
        [InlineData("http://")]
        [InlineData("ftp://host")]
        public void Refuses_what_is_not_an_address(string input)
        {
            Assert.Null(Urls.NormalizeServer(input));
        }

        [Fact]
        public void Media_urls_get_width_and_token()
        {
            Assert.Equal("http://h:8790/api/v1/art/abc?w=400&token=tok", Urls.Media("http://h:8790", "/api/v1/art/abc", "tok", 400));
            Assert.Equal("http://h:8790/api/v1/art/abc?w=7&token=tok", Urls.Media("http://h:8790/", "/api/v1/art/abc?w=7", "tok", 400));
            Assert.Equal("http://h:8790/stream/s/a.mkv?token=xyz", Urls.Media("http://h:8790", "/stream/s/a.mkv?token=xyz", "tok"));
            Assert.Equal("https://cdn.example/x.jpg?token=t", Urls.Media("http://h", "https://cdn.example/x.jpg", "t", 300));
            Assert.Equal("http://h/api/v1/art/a", Urls.Media("http://h", "/api/v1/art/a", null));
            Assert.Null(Urls.Media("http://h", null, "t"));
        }
    }
}
