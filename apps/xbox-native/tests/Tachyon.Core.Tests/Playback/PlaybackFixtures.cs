namespace Tachyon.Core.Tests.Playback
{
    /// <summary>Server answers copied (shortened) from the Android and Apple fixtures.</summary>
    static class PlaybackFixtures
    {
        public const string VersionsJson = """
        [
          {"fileId":"101","label":"4K HDR10 · Remux · Atmos","edition":null,"size":58200000000,"resolution":2160,"hdr":"hdr10","atmos":true,"preferred":true},
          {"fileId":"102","label":"1080p · Blu-ray · 5.1","edition":null,"size":14500000000,"resolution":1080,"preferred":false},
          {"fileId":"103","label":"Director's Cut · 1080p · Blu-ray · 5.1","edition":"Director's Cut","size":16100000000,"resolution":1080},
          {"fileId":"104","label":"Extended · 720p · WEB-DL · stereo","edition":"Extended","size":3900000000,"resolution":720},
          {"fileId":"105","label":"Director's Cut · 720p · WEB-DL · stereo","edition":"Director's Cut","size":3400000,"resolution":720}
        ]
        """;

        public const string PlayExtrasJson = """
        {
          "id": "s2",
          "title": {"id":"e2","kind":"episode","title":"Second","year":2019,"art":{"poster":"/api/v1/art/abc"},"showId":"t","showTitle":"Show","seasonNumber":1,"episodeNumber":2,"code":"S01 E02","durationMs":1500000,"positionMs":null,"unknownField":true},
          "url": "/api/v1/hls/s2/master.m3u8",
          "mime": "application/vnd.apple.mpegurl",
          "container": "mkv",
          "startMs": 0,
          "durationMs": 1500000,
          "ready": true,
          "tracks": [
            {"index":0,"type":"video","codec":"hevc","language":null,"title":null,"default":true},
            {"index":1,"type":"audio","codec":"truehd","language":"eng","title":null,"default":true},
            {"index":2,"type":"audio","codec":"ac3","language":"fre","title":null,"default":false},
            {"index":3,"type":"subtitle","codec":"hdmv_pgs_subtitle","language":"eng","title":null,"default":false}
          ],
          "video": {"codec":"hevc","width":3840,"height":2160,"bitrateKbps":40000},
          "sourceLabel": "WebDAV",
          "next": {"id":"e3","kind":"episode","title":"Third","showTitle":"Show","code":"S01 E03"},
          "method": "transcode",
          "hlsUrl": "/api/v1/hls/s2/master.m3u8",
          "reasons": ["video codec hevc is not supported by the client"],
          "subtitles": [
            {"index":4,"language":"eng","title":"SDH","codec":"subrip","url":"/api/v1/subtitles/s2/4.vtt","external":false,"forced":false,"default":true},
            {"index":1000,"language":"fre","title":"Forced","codec":"srt","url":"/api/v1/subtitles/s2/1000.vtt","external":true,"forced":true,"default":false}
          ],
          "markers": {"introStartMs":30000,"introEndMs":95000,"creditsStartMs":1420000},
          "trickplay": {"intervalMs":10000,"tileWidth":160,"tileHeight":90,"columns":10,"rows":10,"thumbCount":150,"sheetCount":2,"sheetUrl":"/api/v1/titles/e2/trickplay/{n}.jpg"},
          "chapters": [{"startMs":0,"endMs":312000,"title":"Opening"},{"startMs":312000,"endMs":845000,"title":""},{"startMs":845000,"endMs":1500000,"title":"Credits"}],
          "loudness": {"integratedLufs":-14.2,"truePeakDb":-0.4,"gainDb":-5.8},
          "fileId": "103",
          "versions": [{"fileId":"103","label":"x","size":1}]
        }
        """;

        public const string PlainDirectJson = """
        {"id":"s1","title":{"id":"m1","title":"Heat"},"url":"/api/v1/stream/s1","mime":"video/mp4","container":"mp4","startMs":42000,"durationMs":6000000,"method":"direct","hlsUrl":null}
        """;
    }
}
