using System.Collections.Generic;
using System.Linq;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests.Title
{
    public class RichTextTests
    {
        [Theory]
        [InlineData("\"nope\"")]
        [InlineData("42")]
        [InlineData("{}")]
        [InlineData("null")]
        [InlineData("[1,2]")]
        public void AMalformedRichFieldCostsOnlyTheFormatting(string rich)
        {
            var d = TachyonJson.Deserialize<TitleDetail>("{\"id\":\"1\",\"title\":\"Pilot\",\"overview\":\"Plain.\",\"overviewRich\":" + rich + "}");
            Assert.Null(d.OverviewRich);
            Assert.Equal("Plain.", d.Overview);
        }

        [Fact]
        public void AWellFormedRichFieldIsRead()
        {
            var d = TachyonJson.Deserialize<TitleDetail>("{\"id\":\"1\",\"overview\":\"x\",\"overviewRich\":[{\"type\":\"paragraph\",\"spans\":[{\"text\":\"x\",\"bold\":true}]}]}");
            Assert.True(d.OverviewRich.Single().Spans.Single().Bold);
        }

        [Theory]
        [InlineData("http://example.com")]
        [InlineData("https://example.com/a?b=c#d")]
        [InlineData("HTTPS://EXAMPLE.COM")]
        public void Http_and_https_links_open(string url) => Assert.Equal(url, RichText.SafeLink(url));

        [Theory]
        [InlineData("")]
        [InlineData("javascript:alert(1)")]
        [InlineData("java\tscript:x")]
        [InlineData("data:text/html,x")]
        [InlineData("file:///etc/passwd")]
        [InlineData("/relative")]
        [InlineData("//evil.example")]
        [InlineData("mailto:a@b.c")]
        [InlineData("https://")]
        [InlineData("https://u:p@example.com")]
        [InlineData("https://a b")]
        [InlineData("https://x.example/\"y")]
        public void Everything_else_does_not(string url) => Assert.Null(RichText.SafeLink(url));

        [Fact]
        public void Overlong_and_null_links_do_not_open()
        {
            Assert.Null(RichText.SafeLink(null));
            Assert.Null(RichText.SafeLink("https://example.com/" + new string('a', 3000)));
        }

        [Fact]
        public void Blocks_decode_and_unknown_types_survive()
        {
            var d = TachyonJson.Deserialize<TitleDetail>(@"{""id"":""t1"",""title"":""X"",""overview"":""plain"",""overviewRich"":[
                {""type"":""heading"",""level"":2,""spans"":[{""text"":""Hi""}]},
                {""type"":""paragraph"",""spans"":[{""text"":""A ""},{""text"":""bold"",""bold"":true},{""text"":"" site"",""href"":""https://example.com/x""}]},
                {""type"":""list"",""ordered"":true,""start"":3,""items"":[[{""text"":""a"",""italic"":true}]]},
                {""type"":""hologram"",""spans"":[{""text"":""?""}],""future"":1}]}");
            Assert.Equal(4, d.OverviewRich.Count);
            Assert.Equal(2, d.OverviewRich[0].Level);
            Assert.True(d.OverviewRich[1].Spans[1].Bold);
            Assert.Equal(3, d.OverviewRich[2].Start);
            Assert.True(d.OverviewRich[2].Items[0][0].Italic);
            var old = TachyonJson.Deserialize<TitleDetail>(@"{""id"":""t1"",""title"":""X"",""overview"":""plain""}");
            Assert.Null(old.OverviewRich);
        }

        [Fact]
        public void Links_are_collected_once_in_order_and_only_when_safe()
        {
            var blocks = new List<RichBlock>
            {
                new RichBlock { Spans = new List<RichSpan> { new RichSpan { Text = "one", Href = "https://a.example" }, new RichSpan { Text = "x", Href = "javascript:1" } } },
                new RichBlock { Type = "list", Items = new List<List<RichSpan>> {
                    new List<RichSpan> { new RichSpan { Text = "two", Href = "https://b.example" } },
                    new List<RichSpan> { new RichSpan { Text = "again", Href = "https://a.example" } } } },
            };
            var links = RichText.Links(blocks);
            Assert.Equal(new[] { "https://a.example", "https://b.example" }, links.Select(l => l.Key).ToArray());
            Assert.Equal("one", links[0].Value);
            Assert.Equal("b.example", RichText.Host("https://www.b.example/x?y"));
        }
    }
}
