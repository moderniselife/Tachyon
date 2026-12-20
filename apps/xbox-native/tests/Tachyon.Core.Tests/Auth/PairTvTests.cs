using System;
using System.Collections.Generic;
using System.Net;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class PairTvTests
    {
        [Fact]
        public void The_qr_code_holds_the_server_and_the_code()
            => Assert.Equal("tachyon://pair?s=http%3A%2F%2F192.168.1.20%3A8790&c=AB2C3D", PairTv.Link("http://192.168.1.20:8790", "AB2C3D"));

        [Fact]
        public async Task A_code_is_shown_asked_about_and_the_phones_answer_signs_the_tv_in()
        {
            var h = new StubHandler()
                .Json("{\"code\":\"AB2C3D\",\"secret\":\"s3\",\"expiresIn\":600}")
                .Json("{\"status\":\"pending\"}")
                .Json("{\"status\":\"approved\",\"login\":{\"token\":\"tv-token\",\"user\":{\"id\":\"1\",\"name\":\"a\",\"admin\":false},\"profiles\":[]}}");
            var shown = new List<string>();
            var login = await PairTv.RunAsync(Make.Api(h), "http://10.0.0.2:8790", shown.Add, CancellationToken.None, TimeSpan.FromMilliseconds(5));
            Assert.Equal("tv-token", login.Token);
            Assert.Equal(new[] { "AB2C3D" }, shown);
            Assert.Equal("http://10.0.0.2:8790/api/v1/auth/pair/start", h.Requests[0].Uri.ToString());
            Assert.Equal("http://10.0.0.2:8790/api/v1/auth/pair/AB2C3D?secret=s3", h.Requests[1].Uri.ToString());
            Assert.Null(h.Requests[1].Header("Authorization"));
        }

        [Fact]
        public async Task A_code_that_ran_out_is_replaced_by_a_new_one()
        {
            var h = new StubHandler()
                .Json("{\"code\":\"AAAAAA\",\"secret\":\"s1\",\"expiresIn\":600}")
                .Json("{\"error\":{\"code\":\"not_found\",\"message\":\"this code ran out\"}}", HttpStatusCode.NotFound)
                .Json("{\"code\":\"BBBBBB\",\"secret\":\"s2\",\"expiresIn\":600}")
                .Json("{\"status\":\"approved\",\"login\":{\"token\":\"t\",\"user\":{\"id\":\"1\",\"name\":\"a\",\"admin\":false},\"profiles\":[]}}");
            var shown = new List<string>();
            await PairTv.RunAsync(Make.Api(h), "http://x:1", shown.Add, CancellationToken.None, TimeSpan.FromMilliseconds(5));
            Assert.Equal(new[] { "AAAAAA", "BBBBBB" }, shown);
        }
    }
}

namespace Tachyon.Core.Tests
{
    public class QrMatrixTests
    {
        [Fact]
        public void A_sign_in_link_becomes_a_square_with_the_three_corner_markers()
        {
            var m = QrMatrix.Encode(PairTv.Link("http://192.168.1.20:8790", "AB2C3D"));
            Assert.True(m.Length >= 21);
            foreach (var row in m) Assert.Equal(m.Length, row.Length);
            // each corner marker starts with a dark 7-square edge
            for (var i = 0; i < 7; i++) { Assert.True(m[0][i]); Assert.True(m[i][0]); Assert.True(m[0][m.Length - 1 - i]); Assert.True(m[m.Length - 1][i]); }
        }
    }
}
