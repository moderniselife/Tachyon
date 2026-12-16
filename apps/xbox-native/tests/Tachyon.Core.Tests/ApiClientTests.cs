using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class ApiClientTests
    {
        [Fact]
        public void Url_joins_the_server_and_the_api_route()
        {
            var api = new ApiClient("http://tachyon.local:8080/");
            Assert.Equal("http://tachyon.local:8080/api/v1/titles", api.Url("/titles"));
        }
    }
}
