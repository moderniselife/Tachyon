import Foundation

// More JSON shaped exactly like docs/api.md (playback extras, collections, Live TV, music, photos, books).
extension Fixtures {
    static let playTranscodeWithMarkers = #"""
    {"id":"sess9","title":\#(episodeCard),"url":"/api/v1/hls/sess9/master.m3u8","mime":"application/vnd.apple.mpegurl","container":"mkv","startMs":0,"durationMs":1320000,
     "ready":true,"tracks":[{"index":0,"type":"video","codec":"hevc","language":null,"title":null,"default":true},{"index":1,"type":"audio","codec":"truehd","language":"eng","title":null,"default":true}],
     "video":{"codec":"hevc","width":3840,"height":2160,"bitrateKbps":40000},"sourceLabel":"WebDAV · indexed","next":\#(episodeCard),
     "method":"transcode","hlsUrl":"/api/v1/hls/sess9/master.m3u8","reasons":["audio codec truehd is not supported by the client"],
     "subtitles":[{"index":2,"language":"eng","title":"SDH","codec":"subrip","url":"/api/v1/subtitles/sess9/2.vtt","external":false,"forced":false,"default":true},
                  {"index":1000,"language":"fre","title":null,"codec":"srt","url":"/api/v1/subtitles/sess9/1000.vtt","external":true,"forced":true,"default":false}],
     "markers":{"introStartMs":15000,"introEndMs":75000,"creditsStartMs":1250000},
     "trickplay":{"intervalMs":10000,"tileWidth":160,"tileHeight":90,"columns":10,"rows":10,"thumbCount":132,"sheetCount":2,"sheetUrl":"/api/v1/titles/e5/trickplay/{n}.jpg"}}
    """#

    static let loginWithPins = #"""
    {"token":"tok","user":{"id":"u1","name":"joe","admin":true},"profiles":[{"id":"p1","name":"Joe","color":"#7C9CFF","hasPin":true,"maxRating":null},{"id":"p2","name":"Kids","hasPin":false,"maxRating":"PG"}]}
    """#

    static let loginBound = #"""
    {"token":"bound-token","user":{"id":"u1","name":"joe","admin":true},"profiles":[{"id":"p1","name":"Joe","color":"#7C9CFF","hasPin":true,"maxRating":null}]}
    """#

    static let collections = #"""
    [{"id":"c1","name":"Marvel","description":null,"kind":"tmdb","pinned":true,"count":23,"art":[\#(art),\#(art)]},
     {"id":"c2","name":"Recent comedies","description":"Funny stuff","kind":"smart","pinned":false,"count":8,"art":[]}]
    """#

    static let playlists = #"""
    [{"id":"pl1","name":"Friday night","description":null,"count":3,"durationMs":9000000,"art":[\#(art)]}]
    """#

    static let playlistDetail = #"""
    {"id":"pl1","name":"Friday night","description":null,"count":2,"durationMs":9000000,"art":[\#(art)],
     "items":[{"itemId":"i1","title":\#(titleCard)},{"itemId":"i2","title":\#(episodeCard)}]}
    """#

    static let playQueue = #"""
    {"id":"q1","index":0,"count":2,"shuffle":true,"items":[\#(titleCard),\#(episodeCard)]}
    """#

    static let queueStep = #"""
    {"index":1,"count":2,"item":\#(episodeCard)}
    """#

    static let queueEnd = #"""
    {"index":1,"count":2,"item":null}
    """#

    static let marks = #"""
    {"watchlist":["t1"],"favorites":[],"ratings":{"t1":8}}
    """#

    static let titleDetailWithMarks = titleDetail.replacingOccurrences(
        of: "\"seasons\":[\(seasonCard)]}",
        with: "\"seasons\":[\(seasonCard)],\"inWatchlist\":true,\"favorite\":false,\"userRating\":8,\"rating\":7.9}"
    )

    // Live TV
    static let programmeNow = #"""
    {"id":"pg1","channelId":"ch1","start":"2026-12-09T08:30:00Z","stop":"2026-12-09T09:30:00Z","title":"Sunrise","subtitle":"Morning show","description":"News and weather.",
     "episodeNum":"S02E05","categories":["News"],"icon":null,"isNew":true,"isPremiere":false,"recordingId":null,"recordingState":null}
    """#

    static let programmeNext = #"""
    {"id":"pg2","channelId":"ch1","start":"2026-12-09T09:30:00Z","stop":"2026-12-09T10:00:00Z","title":"The Morning Show","subtitle":null,"description":null,
     "episodeNum":null,"categories":[],"icon":"http://x/i.png","isNew":false,"isPremiere":true,"recordingId":"r1","recordingState":"scheduled"}
    """#

    static let channels = #"""
    {"items":[{"id":"ch1","tunerId":"t1","tunerName":"10 Play","number":"10","name":"Channel 10","logo":"/api/v1/art/logo1","hd":true,"groupTitle":null,"enabled":true,"favourite":false,
               "now":\#(programmeNow),"next":\#(programmeNext)},
              {"id":"ch2","tunerId":"t1","tunerName":"10 Play","number":"7.1","name":"Seven","logo":null,"hd":false,"groupTitle":"News","enabled":true,"favourite":true}]}
    """#

    static let liveStatus = #"""
    {"enabled":true,"canPlay":true,"canRecord":true,"tuners":[{"id":"t1","name":"10 Play","tunerCount":2,"inUse":0,"recordings":0,"enabled":true,"channels":24}]}
    """#

    static let guide = #"""
    {"start":"2026-12-09T07:00:00Z","end":"2026-12-09T13:00:00Z","channels":[{"channelId":"ch1","programmes":[\#(programmeNow),\#(programmeNext)]},{"channelId":"ch2","programmes":[]}]}
    """#

    static let recording = #"""
    {"id":"r1","ruleId":null,"channelId":"ch1","programmeId":"pg2","channelName":"Channel 10","title":"The Morning Show","subtitle":null,"description":null,
     "episodeNum":null,"icon":null,"isNew":false,"start":"2026-12-09T09:30:00Z","stop":"2026-12-09T10:00:00Z","padBeforeSecs":60,"padAfterSecs":180,
     "state":"recorded","detail":null,"filePath":"The Morning Show/The Morning Show - 2026-12-09 0930.mkv","sizeBytes":123456,"titleId":"e77",
     "startedAt":"2026-12-09T09:29:00Z","finishedAt":"2026-12-09T10:03:00Z","createdAt":"2026-12-08T01:00:00Z"}
    """#

    static let recordings = "{\"items\":[\(recording)]}"

    static let rule = #"""
    {"id":"ru1","kind":"series","title":"The Morning Show","keyword":null,"channelId":null,"newOnly":false,"padBeforeSecs":60,"padAfterSecs":180,"keepLast":5,"enabled":true,"createdAt":"2026-12-08T01:00:00Z"}
    """#

    static let livePlay = #"""
    {"id":"live1","live":true,"channel":{"id":"ch1","tunerId":"t1","tunerName":"10 Play","number":"10","name":"Channel 10","logo":null,"hd":true,"groupTitle":null,"enabled":true,"favourite":false},
     "now":\#(programmeNow),"next":null,"url":"/api/v1/livetv/hls/live1/index.m3u8","hlsUrl":"/api/v1/livetv/hls/live1/index.m3u8",
     "mime":"application/vnd.apple.mpegurl","method":"remux","reasons":[],"startMs":0,"durationMs":null}
    """#

    // Music
    static let trackJson = #"""
    "id":"tr1","title":"Intro","artist":"Band","albumArtist":"Band","artistId":"ar1","album":"First","albumId":"al1","disc":1,"track":1,
    "durationMs":183000,"codec":"flac","bitrateKbps":900,"sampleRate":44100,"channels":2,"bitDepth":16,"year":2020,"genre":"Rock","art":"/api/v1/art/cover1"
    """#

    static let musicQueue = #"""
    {"index":1,"items":[
      {\#(trackJson),"url":"/api/v1/music/tracks/tr1/stream","mime":"audio/flac","method":"direct","continuesToNext":true,
       "replayGain":{"trackGain":-6.5,"trackPeak":0.98,"albumGain":-7.0,"albumPeak":1.0},"gapless":{"encoderDelay":576,"encoderPadding":1105,"sampleRate":44100}},
      {"id":"tr2","title":"Second","artist":"Band","albumArtist":"Band","artistId":"ar1","album":"First","albumId":"al1","disc":1,"track":2,
       "durationMs":200000,"codec":"opus","bitrateKbps":128,"sampleRate":48000,"channels":2,"bitDepth":null,"year":2020,"genre":"Rock","art":"/api/v1/art/cover1",
       "url":"/api/v1/music/tracks/tr2/stream?codec=aac","mime":"audio/mp4","method":"transcode","continuesToNext":false,"replayGain":null,"gapless":null}]}
    """#

    static let albumCard = #"""
    {"id":"al1","title":"First","artist":"Band","artistId":"ar1","year":2020,"genre":"Rock","compilation":false,"trackCount":2,"durationMs":383000,"art":\#(art),"meta":"2020 · 2 tracks"}
    """#

    static let albumDetail = #"""
    {"id":"al1","title":"First","artist":"Band","artistId":"ar1","year":2020,"genre":"Rock","compilation":false,"trackCount":2,"durationMs":383000,"art":\#(art),"meta":"2020 · 2 tracks",
     "discs":1,"tracks":[{\#(trackJson)}]}
    """#

    static let artistDetail = #"""
    {"id":"ar1","name":"Band","albumCount":1,"trackCount":2,"art":\#(art),"meta":"1 album","albums":[\#(albumCard)]}
    """#

    // Photos
    static func photo(_ id: String, _ takenAt: String) -> String {
        "{\"id\":\"\(id)\",\"takenAt\":\"\(takenAt)\",\"takenExif\":true,\"width\":4000,\"height\":3000,\"folder\":\"2024/Trip\",\"name\":\"\(id).jpg\",\"thumb\":\"/api/v1/photos/\(id)/thumb\"}"
    }

    // Books
    static let bookCard = #"""
    {"id":"b1","kind":"audiobook","title":"Dune","author":"Frank Herbert","series":"Dune","seriesIndex":1,"format":"m4b","year":1965,"pages":null,"durationMs":72000000,
     "art":\#(art),"meta":"20h","progress":0.25,"finished":false}
    """#

    static let bookDetail = #"""
    {"id":"b1","kind":"audiobook","title":"Dune","author":"Frank Herbert","series":"Dune","seriesIndex":1,"format":"m4b","year":1965,"pages":null,"durationMs":72000000,
     "art":\#(art),"meta":"20h","progress":0.25,"finished":false,
     "description":"Spice.","publisher":"Chilton","language":"en","isbn":null,"fileUrl":null,"mime":"audio/mp4","pagesUrl":null,
     "chapters":[{"index":0,"title":"Opening","startMs":0,"endMs":600000},{"index":1,"title":"Book One","startMs":600000,"endMs":null}],
     "parts":[{"index":0,"title":"Part 1","durationMs":36000000,"startMs":0,"url":"/api/v1/books/b1/parts/0","mime":"audio/mpeg"},
              {"index":1,"title":"Part 2","durationMs":36000000,"startMs":36000000,"url":"/api/v1/books/b1/parts/1","mime":"audio/mpeg"}],
     "resume":{"position":"18000000","percent":0.25,"finished":false,"updatedAt":"2026-12-08T10:00:00Z"}}
    """#
}
