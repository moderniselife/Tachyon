using System.Linq;
using Newtonsoft.Json;
using Tachyon.Core.Playback;
using Xunit;

namespace Tachyon.Core.Tests.Playback
{
    // Ported from apps/android VersionsTest.kt (decoding, grouping, labels, default / resolve, request body).
    public class PlaybackModelsTests
    {
        static readonly JsonSerializerSettings Json = ApiClientAccess.Settings;
        // A fresh list per use: some tests change it.
        static System.Collections.Generic.List<MediaVersion> Load() =>
            JsonConvert.DeserializeObject<System.Collections.Generic.List<MediaVersion>>(PlaybackFixtures.VersionsJson, Json);

        [Fact]
        public void VersionsDecode()
        {
            var Versions = Load();
            Assert.Equal(5, Versions.Count);
            var v = Versions[0];
            Assert.Equal("101", v.FileId);
            Assert.Equal(58_200_000_000L, v.Size);
            Assert.Equal(2160, v.Resolution);
            Assert.Equal("hdr10", v.Hdr);
            Assert.True(v.Atmos);
            Assert.True(v.Preferred);
            Assert.Null(v.Edition);
            Assert.Equal("Director's Cut", Versions[2].Edition);
        }

        [Fact]
        public void PlaySessionCarriesFileIdVersionsAndExtras()
        {
            var s = JsonConvert.DeserializeObject<PlaySession>(PlaybackFixtures.PlayExtrasJson, Json);
            Assert.Equal("103", s.FileId);
            Assert.Single(s.Versions);
            Assert.True(s.IsHls);
            Assert.Equal("/api/v1/hls/s2/master.m3u8", s.PlaybackUrl);
            Assert.Equal("Show: Second", s.Title.DisplayTitle);
            Assert.Equal("e3", s.Next.Id);
            Assert.Equal(new[] { 1, 2 }, s.AudioTracks.Select(t => t.Index).ToArray());
            Assert.True(s.Tracks[1].IsDefault);
            Assert.Equal(95_000, s.Markers.IntroEndMs);
            Assert.Equal(150, s.Trickplay.ThumbCount);
            Assert.Equal(3, s.Chapters.Count);
            Assert.Equal(-5.8, s.Loudness.GainDb);
            Assert.True(s.Subtitles[0].IsDefault);
            Assert.True(s.Subtitles[1].Forced);
        }

        [Fact]
        public void DirectSessionUsesItsOwnUrl()
        {
            var s = JsonConvert.DeserializeObject<PlaySession>(PlaybackFixtures.PlainDirectJson, Json);
            Assert.False(s.IsHls);
            Assert.Equal("/api/v1/stream/s1", s.PlaybackUrl);
            Assert.Null(s.FileId);
            Assert.Empty(s.Versions);
            Assert.Empty(s.Chapters);
            Assert.Null(s.Markers);
        }

        [Fact]
        public void GroupsByEditionInOrderOfFirstAppearance()
        {
            var Versions = Load();
            var g = VersionLogic.GroupByEdition(Versions);
            Assert.Equal(new string[] { null, "Director's Cut", "Extended" }, g.Select(x => x.Edition).ToArray());
            Assert.Equal(new[] { "Standard", "Director's Cut", "Extended" }, g.Select(x => x.Name).ToArray());
            Assert.Equal(new[] { "101", "102" }, g[0].Versions.Select(v => v.FileId).ToArray());
            Assert.Equal(new[] { "103", "105" }, g[1].Versions.Select(v => v.FileId).ToArray());
            Assert.Equal(new[] { "104" }, g[2].Versions.Select(v => v.FileId).ToArray());
            Assert.Empty(VersionLogic.GroupByEdition(new MediaVersion[0]));
        }

        [Fact]
        public void RowTextHasLabelAndDecimalSize()
        {
            var Versions = Load();
            Assert.Equal("4K HDR10 · Remux · Atmos · 58.2 GB", VersionLogic.Text(Versions[0]));
            Assert.Equal("Director's Cut · 720p · WEB-DL · stereo · 3.4 MB", VersionLogic.Text(Versions[4]));
            Assert.Equal("0 B", VersionLogic.Bytes(0));
            Assert.Equal("999 B", VersionLogic.Bytes(999));
            Assert.Equal("1.50 KB", VersionLogic.Bytes(1500));
        }

        [Fact]
        public void DefaultIsThePreferredElseFirst()
        {
            var Versions = Load();
            Assert.Equal("101", VersionLogic.Default(Versions).FileId);
            foreach (var v in Versions) v.Preferred = false;
            Assert.Equal("101", VersionLogic.Default(Versions).FileId);
            Versions[1].Preferred = true;
            Assert.Equal("102", VersionLogic.Default(Versions).FileId);
            Versions[1].Preferred = false;
            Versions[0].Preferred = true;
            Assert.Null(VersionLogic.Default(new MediaVersion[0]));
        }

        [Fact]
        public void ResolveFallsBackWhenPickIsGone()
        {
            var Versions = Load();
            Assert.Equal("103", VersionLogic.Resolve(Versions, "103").FileId);
            Assert.Equal("101", VersionLogic.Resolve(Versions, "999").FileId);
            Assert.Equal("101", VersionLogic.Resolve(Versions, null).FileId);
        }

        [Fact]
        public void PlayRequestSendsFileIdOnlyWhenPicked()
        {
            var dp = new DeviceProfile { Containers = { "mp4" }, VideoCodecs = { "h264" }, AudioCodecs = { "aac" }, MaxHeight = 1080, Subtitles = { "vtt" }, Hls = true };
            var with = JsonConvert.SerializeObject(new PlayRequest { Profile = dp, StartMs = 5000, FileId = "103" }, Json);
            Assert.Contains("\"fileId\":\"103\"", with);
            Assert.Contains("\"startMs\":5000", with);
            Assert.Contains("\"maxHeight\":1080", with);
            Assert.Contains("\"videoCodecs\":[\"h264\"]", with);
            var without = JsonConvert.SerializeObject(new PlayRequest { Profile = dp }, Json);
            Assert.DoesNotContain("fileId", without);
            Assert.DoesNotContain("audioIndex", without);
        }
    }

    static class ApiClientAccess
    {
        // The same settings the client uses (internal to Core, so a copy that must stay in step).
        public static readonly JsonSerializerSettings Settings = new JsonSerializerSettings
        {
            ContractResolver = new Newtonsoft.Json.Serialization.CamelCasePropertyNamesContractResolver(),
            NullValueHandling = NullValueHandling.Ignore,
        };
    }
}
