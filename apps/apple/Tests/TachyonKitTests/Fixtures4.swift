import Foundation

// JSON shaped exactly like docs/api.md: chapters, loudness, OpenSubtitles downloads and Requests (Seerr).
extension Fixtures {
    static let playWithChaptersLoudness = #"""
    {"id":"sess7","title":\#(episodeCard),"url":"/api/v1/hls/sess7/master.m3u8","mime":"application/vnd.apple.mpegurl","container":"mkv","startMs":0,"durationMs":1500000,
     "ready":true,"tracks":[],"video":{"codec":"h264","width":1920,"height":1080,"bitrateKbps":8000},"sourceLabel":"WebDAV","next":null,
     "method":"remux","hlsUrl":"/api/v1/hls/sess7/master.m3u8","reasons":["container mkv is not supported by the client"],
     "subtitles":[{"index":4,"language":"eng","title":"SDH","codec":"subrip","url":"/api/v1/subtitles/sess7/4.vtt","external":false,"forced":false,"default":true},
                  {"index":2000,"language":"en","title":"OS Movie.2010.1080p.BluRay","codec":"webvtt","url":"/api/v1/subtitles/sess7/2000.vtt","external":true,"forced":false,"default":false}],
     "chapters":[{"startMs":0,"endMs":312000,"title":"Opening"},{"startMs":312000,"endMs":845000,"title":""},{"startMs":845000,"endMs":1500000,"title":"Credits"}],
     "loudness":{"integratedLufs":-14.2,"truePeakDb":-0.4,"gainDb":-5.8}}
    """#

    static let subtitlesStatus = #"{"enabled":true}"#

    static let preferences = #"{"subtitleLanguage":"fr"}"#

    static let subtitleSearch = #"""
    {"items":[{"osFileId":1955012345,"language":"en","release":"Movie.2010.1080p.BluRay.x264-GRP","downloads":12400,"hearingImpaired":false,"machineTranslated":false,"aiTranslated":false,"trusted":true,"fps":23.976},
              {"osFileId":1955012346,"language":"en","release":"","downloads":1,"hearingImpaired":true,"machineTranslated":true,"aiTranslated":true,"trusted":false,"fps":null}]}
    """#

    static let subtitleDownload = #"{"saved":true,"remaining":18,"resetTime":"2026-12-10T00:00:00.000Z"}"#

    static let requestsStatus = #"{"enabled":true,"canRequest":true}"#

    static let requestSearch = #"""
    {"items":[{"mediaType":"movie","tmdbId":603,"title":"The Matrix","year":1999,"overview":"A hacker learns the truth.","poster":"https://image.tmdb.org/t/p/w342/f89U3ADr1oiB1s9GkdPOEpXUk5H.jpg","status":"none","titleId":null},
              {"mediaType":"tv","tmdbId":1396,"title":"Breaking Bad","year":2008,"overview":null,"poster":null,"status":"partial","titleId":null},
              {"mediaType":"movie","tmdbId":27205,"title":"Inception","year":2010,"overview":"Dreams within dreams.","poster":null,"status":"available","titleId":"t42"}]}
    """#

    static let requestList = #"""
    {"items":[{"id":"r1","user":"joe","mediaType":"movie","tmdbId":603,"title":"The Matrix","year":1999,"poster":null,"seasons":null,"status":"pending","createdAt":"2026-12-08T10:00:00Z","titleId":null},
              {"id":"r2","user":"joe","mediaType":"tv","tmdbId":1396,"title":"Breaking Bad","year":2008,"poster":null,"seasons":[1,2],"status":"approved","createdAt":"2026-12-07T10:00:00Z","titleId":null}]}
    """#
}
