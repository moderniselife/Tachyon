import Foundation

// JSON shaped exactly like docs/api.md.
enum Fixtures {
    static let art = ##"{"poster":"/api/v1/art/p1","backdrop":"/api/v1/art/b1","thumb":null,"bg":"#E8DCC4","ink":"#1B1B1B"}"##

    static let titleCard = #"""
    {"id":"t1","kind":"show","title":"The Office","year":2005,"badge":"binge-ready","art":\#(art),"meta":"201 eps","progress":0.46,"playable":true}
    """#

    static let seasonCard = #"""
    {"id":"s2","kind":"season","title":"Season 2","year":2006,"badge":null,"art":{"poster":null,"backdrop":null,"thumb":null,"bg":"#B9A27C","ink":"#111111"},"meta":"22 eps","progress":null,"playable":true,"number":2}
    """#

    static let episodeCard = #"""
    {"id":"e5","kind":"episode","title":"Performance Review","year":2006,"badge":null,"art":\#(art),"meta":"22m","progress":0.46,"playable":true,
     "showId":"t1","showTitle":"The Office","seasonNumber":2,"episodeNumber":5,"absoluteNumber":null,"code":"S02 E05","durationMs":1320000,"positionMs":607000,"watched":false,"ready":true,"overview":"Michael gets ready for his review."}
    """#

    static let home = #"""
    {"hero":{"id":"t9","kind":"show","title":"One Piece","year":1999,"badge":"new-episode","art":\#(art),"meta":"1093 eps","progress":0.25,"playable":true,
             "overview":"Luffy sails on.","label":"New episode","next":\#(episodeCard)},
     "rows":[{"id":"continue","title":"Continue watching","style":"landscape","items":[\#(episodeCard)]},
             {"id":"recently-added:lib1","title":"Recently added","style":"poster","items":[\#(titleCard)]}]}
    """#

    static let heroNull = #"{"hero":null,"rows":[]}"#

    static let libraries = #"""
    [{"id":"lib1","name":"Anime","kind":"anime","count":3434,"countLabel":"3,434"},
     {"id":"lib2","name":"Movies","kind":"movies","count":41902,"countLabel":"41,902"}]
    """#

    static func page(items: [String], next: String?) -> String {
        "{\"items\":[\(items.joined(separator: ","))],\"nextCursor\":\(next.map { "\"\($0)\"" } ?? "null")}"
    }

    static let titleDetail = #"""
    {"id":"t1","kind":"show","title":"The Office","year":2005,"badge":"binge-ready","art":\#(art),"meta":"201 eps","progress":0.46,"playable":true,
     "overview":"A mockumentary.","genres":["Comedy"],"runtimeMs":1320000,"firstAired":"2005-03-24","lastAired":"2013-05-16","seasonCount":9,"episodeCount":201,"readyCount":201,
     "tags":["1080p","Dolby Digital 5.1"],"next":\#(episodeCard),"seasons":[\#(seasonCard)]}
    """#

    static let children = "[\(episodeCard),\(titleCard)]"

    static let playDirectMkv = #"""
    {"id":"sess1","title":\#(episodeCard),"url":"/stream/webdav/a/b.mkv?token=abc","mime":"video/x-matroska","container":"mkv","startMs":607000,"durationMs":1320000,
     "ready":true,"tracks":[{"index":0,"type":"video","codec":"hevc","language":null,"title":null,"default":true},{"index":1,"type":"audio","codec":"aac","language":"eng","title":"Stereo","default":true}],
     "video":{"codec":"hevc","width":1920,"height":1080,"bitrateKbps":4100},"sourceLabel":"WebDAV · indexed","next":null}
    """#

    static let playHls = #"""
    {"id":"sess2","title":\#(titleCard),"url":"/stream/webdav/a/b.mkv?token=abc","mime":"video/x-matroska","container":"mkv","startMs":0,"durationMs":null,
     "ready":false,"tracks":[],"video":null,"sourceLabel":"WebDAV","next":\#(episodeCard),
     "method":"remux","hlsUrl":"/hls/sess2/index.m3u8?token=abc","subtitles":[{"index":2,"language":"eng","title":"English","url":"/subs/2.vtt","default":false}]}
    """#

    static let playMp4 = #"""
    {"id":"sess3","title":\#(titleCard),"url":"/stream/local/film.mp4","mime":"video/mp4","container":"mp4","startMs":0,"durationMs":7860000,
     "ready":true,"tracks":[],"video":null,"sourceLabel":"Local","next":null,"method":"direct"}
    """#

    static let login = #"""
    {"token":"tok","user":{"id":"u1","name":"joe","admin":true},"profiles":[{"id":"p1","name":"Joe"},{"id":"p2","name":"Kids","color":"#F472B6","icon":"\ud83d\udc3c"}]}
    """#

    static let status = #"""
    {"version":"0.1.0","indexedBytes":1000,"totalBytes":2000,"sources":[{"name":"WebDAV","online":true,"latencyMs":12}],"medianStartMs":140}
    """#
}
