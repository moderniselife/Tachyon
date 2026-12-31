import XCTest
import TachyonKit

final class ModelTests: XCTestCase {
    private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
        try JSONDecoder().decode(T.self, from: Data(json.utf8))
    }

    func testTitleCard() throws {
        let c = try decode(TitleCard.self, Fixtures.titleCard)
        XCTAssertEqual(c.id, "t1")
        XCTAssertEqual(c.kind, .show)
        XCTAssertEqual(c.badge, .bingeReady)
        XCTAssertEqual(c.art.bg, "#E8DCC4")
        XCTAssertNil(c.art.thumb)
        XCTAssertEqual(c.progress, 0.46)
        XCTAssertNil(c.number)
    }

    func testArtBackdropFocusIsOptional() throws {
        let with = try decode(Art.self, ##"{"poster":null,"backdrop":"/api/v1/art/b1","thumb":null,"bg":"#111111","ink":"#EEEEEE","backdropFocus":{"x":0.703,"y":0.324}}"##)
        XCTAssertEqual(with.backdropFocus, Focus(x: 0.703, y: 0.324))
        // an older server, or art the server has not looked at yet
        let without = try decode(Art.self, Fixtures.art)
        XCTAssertNil(without.backdropFocus)
    }

    func testCropFocusKeepsTheFaceInViewOnAPhone() {
        // a 16:9 picture (1500 x 844 points once filled) in a 390 x 844 frame: 26 % of it shows
        let phone = 390.0 / 844.0, wide = 16.0 / 9.0
        let p = CropFocus.position(Focus(x: 0.2, y: 0.4), imageAspect: wide, boxAspect: phone)
        XCTAssertEqual(p.x, 0.0948, accuracy: 0.002)
        XCTAssertEqual(p.y, 0.5)
        // 1920 x 1080 filled into 390 x 844 is 1500.4 x 844 points: the picture moves right by
        // (0.5 - 0.0948) * 1110.4 = 449.9 so 0.2 of its width (300 points) lands mid-frame
        let o = CropFocus.offset(Focus(x: 0.2, y: 0.4), image: (1920, 1080), box: (390, 844))
        XCTAssertEqual(o.dx, 449.9, accuracy: 1.0)
        XCTAssertEqual(o.dy, 0, accuracy: 0.001)
        // centred focus or none: no move
        XCTAssertEqual(CropFocus.offset(Focus(x: 0.5, y: 0.5), image: (1920, 1080), box: (390, 844)).dx, 0, accuracy: 0.01)
        XCTAssertEqual(CropFocus.offset(nil, image: (1920, 1080), box: (390, 844)).dx, 0)
        // the edges stop it: a face at the far left moves the picture all the way
        XCTAssertEqual(CropFocus.offset(Focus(x: 0.02, y: 0.5), image: (1920, 1080), box: (390, 844)).dx, 555.2, accuracy: 0.5)
        // wide frame: top and bottom are cropped instead
        let w = CropFocus.position(Focus(x: 0.9, y: 0.6), imageAspect: wide, boxAspect: 2.4)
        XCTAssertEqual(w.x, 0.5)
        XCTAssertEqual(w.y, 0.8855, accuracy: 0.002)
    }

    func testSeasonCardNumberAndNullBadge() throws {
        let c = try decode(TitleCard.self, Fixtures.seasonCard)
        XCTAssertEqual(c.number, 2)
        XCTAssertNil(c.badge)
        XCTAssertNil(c.art.poster)
    }

    func testEpisodeCard() throws {
        let e = try decode(EpisodeCard.self, Fixtures.episodeCard)
        XCTAssertEqual(e.showId, "t1")
        XCTAssertEqual(e.code, "S02 E05")
        XCTAssertEqual(e.positionMs, 607000)
        XCTAssertNil(e.absoluteNumber)
        XCTAssertTrue(e.ready)
    }

    func testHomeWithMixedRows() throws {
        let h = try decode(HomeData.self, Fixtures.home)
        XCTAssertEqual(h.hero?.card.title, "One Piece")
        XCTAssertEqual(h.hero?.label, "New episode")
        XCTAssertEqual(h.hero?.next?.code, "S02 E05")
        XCTAssertEqual(h.rows.count, 2)
        XCTAssertEqual(h.rows[0].style, .landscape)
        XCTAssertNotNil(h.rows[0].items[0].episode)
        XCTAssertEqual(h.rows[0].items[0].destinationId, "t1")
        XCTAssertNil(h.rows[1].items[0].episode)
    }

    func testHeroMayBeNull() throws {
        let h = try decode(HomeData.self, Fixtures.heroNull)
        XCTAssertNil(h.hero)
        XCTAssertTrue(h.rows.isEmpty)
    }

    func testLibraries() throws {
        let l = try decode([Library].self, Fixtures.libraries)
        XCTAssertEqual(l.map(\.kind), [.anime, .movies])
        XCTAssertEqual(l[0].countLabel, "3,434")
    }

    func testTitleDetail() throws {
        let d = try decode(TitleDetail.self, Fixtures.titleDetail)
        XCTAssertEqual(d.title, "The Office")
        XCTAssertEqual(d.genres, ["Comedy"])
        XCTAssertEqual(d.seasons.first?.number, 2)
        XCTAssertEqual(d.tags.count, 2)
        XCTAssertEqual(d.next?.id, "e5")
        XCTAssertFalse(d.watched)
        let done = try decode(TitleDetail.self, Fixtures.titleDetail.replacingOccurrences(of: "\"playable\":true,", with: "\"playable\":true,\"watched\":true,"))
        XCTAssertTrue(done.watched)
    }

    func testTitleDetailAgeRating() throws {
        let plain = try decode(TitleDetail.self, Fixtures.titleDetail)
        XCTAssertTrue(plain.certifications.isEmpty)
        XCTAssertNil(plain.certification(region: "AU"))
        let json = Fixtures.titleDetail.replacingOccurrences(of: "\"title\":\"The Office\"", with: "\"title\":\"The Office\",\"certifications\":{\"GB\":\"15\",\"US\":\"TV-14\",\"DE\":\"\"}")
        let d = try decode(TitleDetail.self, json)
        XCTAssertEqual(d.certification(region: "GB"), "15")
        XCTAssertEqual(d.certification(region: "AU"), "TV-14")
        XCTAssertEqual(d.certification(region: nil), "TV-14")
    }

    func testChildrenMixedKinds() throws {
        let kids = try decode([MediaCard].self, Fixtures.children)
        XCTAssertNotNil(kids[0].episode)
        XCTAssertNil(kids[1].episode)
    }

    func testPlaySessionWithoutHlsFields() throws {
        let s = try decode(PlaySession.self, Fixtures.playDirectMkv)
        XCTAssertEqual(s.container, "mkv")
        XCTAssertNil(s.method)
        XCTAssertNil(s.hlsUrl)
        XCTAssertNil(s.subtitles)
        XCTAssertEqual(s.startMs, 607000)
        XCTAssertEqual(s.tracks.count, 2)
        XCTAssertEqual(s.tracks[1].type, .audio)
        XCTAssertEqual(s.video?.height, 1080)
    }

    func testPlaySessionWithHls() throws {
        let s = try decode(PlaySession.self, Fixtures.playHls)
        XCTAssertEqual(s.method, "remux")
        XCTAssertEqual(s.hlsUrl, "/hls/sess2/index.m3u8?token=abc")
        XCTAssertEqual(s.subtitles?.first?.language, "eng")
        XCTAssertNil(s.durationMs)
        XCTAssertEqual(s.next?.code, "S02 E05")
    }

    func testMalformedSubtitlesDoNotBreakPlayback() throws {
        let json = Fixtures.playMp4.replacingOccurrences(of: "\"method\":\"direct\"", with: "\"method\":\"direct\",\"subtitles\":[1,2]")
        let s = try decode(PlaySession.self, json)
        XCTAssertNil(s.subtitles)
    }

    func testLoginAndStatus() throws {
        let l = try decode(LoginResponse.self, Fixtures.login)
        XCTAssertEqual(l.token, "tok")
        XCTAssertEqual(l.profiles.count, 2)
        XCTAssertEqual(l.profiles[1].color, "#F472B6")
        // an icon replaces the first letter; without one the letter shows
        XCTAssertEqual(l.profiles[1].icon, "\u{1F43C}")
        XCTAssertEqual(l.profiles[1].mark, "\u{1F43C}")
        XCTAssertNil(l.profiles[0].icon)
        XCTAssertEqual(l.profiles[0].mark, "J")
        let s = try decode(ServerStatus.self, Fixtures.status)
        XCTAssertEqual(s.sources.first?.latencyMs, 12)
    }

    func testUnknownBadgeAndKindAreTolerated() throws {
        let json = Fixtures.titleCard.replacingOccurrences(of: "binge-ready", with: "shiny").replacingOccurrences(of: "\"show\"", with: "\"collection\"")
        let c = try decode(TitleCard.self, json)
        XCTAssertEqual(c.badge, .other)
        XCTAssertEqual(c.kind, .other)
    }

    func testPlayProfileEncoding() throws {
        let data = try JSONEncoder().encode(PlayRequestBody(profile: .apple))
        let obj = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        let p = try XCTUnwrap(obj["profile"] as? [String: Any])
        XCTAssertEqual(p["containers"] as? [String], ["mp4", "mov"])
        XCTAssertEqual(p["hls"] as? Bool, true)
        XCTAssertEqual(p["audioCodecs"] as? [String], ["aac", "ac3", "eac3"])
        XCTAssertEqual(p["hardwareH264Only"] as? Bool, true)
        // stereo unless "Keep surround sound" is on: the server mixes surround down with the voices at full level
        XCTAssertEqual(p["maxAudioChannels"] as? Int, 2)
    }

    func testKeepSurroundLeavesTheChannelLimitOut() throws {
        let d = try XCTUnwrap(UserDefaults(suiteName: "keep-surround-test"))
        d.removePersistentDomain(forName: "keep-surround-test")
        // Automatic (nothing saved): follows the output
        XCTAssertEqual(AppSettings.preferredAudioChannels(defaults: d, outputChannels: 2), 2)
        XCTAssertNil(AppSettings.preferredAudioChannels(defaults: d, outputChannels: 6))
        XCTAssertNil(AppSettings.preferredAudioChannels(defaults: d, outputChannels: 8))
        let s = AppSettings(defaults: d)
        XCTAssertNil(s.keepSurround)
        // an explicit choice always wins
        s.keepSurround = true
        XCTAssertNil(AppSettings.preferredAudioChannels(defaults: d, outputChannels: 2))
        s.keepSurround = false
        XCTAssertEqual(AppSettings.preferredAudioChannels(defaults: d, outputChannels: 8), 2)
        s.keepSurround = nil
        XCTAssertNil(s.keepSurround)
        XCTAssertNil(AppSettings.preferredAudioChannels(defaults: d, outputChannels: 6))
        let data = try JSONEncoder().encode(PlayRequestBody(profile: PlayProfile(maxAudioChannels: nil)))
        let p = try XCTUnwrap((JSONSerialization.jsonObject(with: data) as? [String: Any])?["profile"] as? [String: Any])
        XCTAssertNil(p["maxAudioChannels"])
    }

    func testSurroundNoteSaysWhatIsHappening() {
        XCTAssertTrue(SurroundChoice.note(setting: nil, outputChannels: 8).hasPrefix("Automatic (surround)"))
        XCTAssertTrue(SurroundChoice.note(setting: nil, outputChannels: 2).hasPrefix("Automatic (stereo)"))
        XCTAssertTrue(SurroundChoice.note(setting: true, outputChannels: 2).hasPrefix("On:"))
        XCTAssertTrue(SurroundChoice.note(setting: false, outputChannels: 8).hasPrefix("Off:"))
        XCTAssertFalse(SurroundChoice.outputTakesSurround(channels: 2))
        XCTAssertTrue(SurroundChoice.outputTakesSurround(channels: 6))
    }
}

final class ServerDiscoveryTests: XCTestCase {
    func testAUdpAnswerBecomesAServerAtTheSenderAddress() {
        let json = #"{"id":"abc123","name":"Home","port":8790,"v":"1"}"#
        let s = ServerDiscovery.parseProbeReply(Data(json.utf8), host: "192.168.1.20")
        XCTAssertEqual(s, FoundServer(id: "abc123", name: "Home", url: "http://192.168.1.20:8790"))
    }

    func testAnswersThatAreNotTachyonAreIgnored() {
        for json in ["hello", #"{"id":"","name":"x","port":8790}"#, #"{"id":"a","name":"x","port":0}"#,
                     #"{"Address":"http://10.0.0.2:8096","Id":"x","Name":"jf"}"#] {
            XCTAssertNil(ServerDiscovery.parseProbeReply(Data(json.utf8), host: "10.0.0.2"), json)
        }
    }

    func testIpv6HostsGetBracketsAndLoseTheZone() {
        XCTAssertEqual(ServerDiscovery.url(host: "fe80::1%en0", port: 8790), "http://[fe80::1]:8790")
        XCTAssertEqual(ServerDiscovery.url(host: "10.0.0.5", port: 80), "http://10.0.0.5:80")
    }

    func testBonjourTextRecordsGiveTheSameServer() {
        XCTAssertEqual(ServerDiscovery.fromTxt(["id": "abc", "name": "Home", "v": "1"], host: "10.0.0.5", port: 8790),
                       FoundServer(id: "abc", name: "Home", url: "http://10.0.0.5:8790"))
        XCTAssertNil(ServerDiscovery.fromTxt(["name": "x"], host: "10.0.0.5", port: 8790))
        XCTAssertEqual(ServerDiscovery.fromTxt(["id": "a"], host: "10.0.0.5", port: 8790)?.name, "Tachyon")
    }
}

final class InviteLinkTests: XCTestCase {
    func testTheAddressShownIsHostAndPortOnly() {
        XCTAssertEqual(InviteLink(server: "https://u:pw@tv.example.com:8443/x?y=1", code: "ABCD2345", name: "n").address, "tv.example.com:8443")
    }

    func testTheLandingPageLinkGivesServerCodeAndName() {
        let l = InviteLink.parse("https://\(InviteLink.landingHost)/join#s=https%3A%2F%2Ftv%2Eexample%2Ecom%3A8443&c=abcd2345&n=Home%20%26%20Co")
        XCTAssertEqual(l, InviteLink(server: "https://tv.example.com:8443", code: "ABCD2345", name: "Home & Co"))
    }

    func testTheAppLinkTheLandingPageOpensGivesTheSame() {
        XCTAssertEqual(InviteLink.parse("tachyon://join?s=http%3A%2F%2F10.0.0.2%3A8790&c=ABCD2345&n=Home"),
                       InviteLink(server: "http://10.0.0.2:8790", code: "ABCD2345", name: "Home"))
        XCTAssertEqual(InviteLink.parse("tachyon://join?s=http%3A%2F%2Fa%3A1&c=ABCD2345")?.name, "a Tachyon server")
    }

    func testAnythingElseIsNotAnInvite() {
        for t in ["", "hello", "https://example.com/join#s=http%3A%2F%2Fa%3A1&c=ABCD2345",
                  "tachyon://join?s=javascript%3Aalert(1)&c=ABCD2345", "tachyon://join?s=http%3A%2F%2Fa%3A1&c=x",
                  "tachyon://party/ABCDEF"] {
            XCTAssertNil(InviteLink.parse(t), t)
        }
    }
}

final class ServerListTests: XCTestCase {
    private func settings() -> AppSettings {
        let name = "test.servers.\(UUID().uuidString)"
        let d = UserDefaults(suiteName: name)!
        d.removePersistentDomain(forName: name)
        return AppSettings(defaults: d)
    }

    func testTheServerFromBeforeTheListIsOnTheListWithoutAnyStep() {
        let d = UserDefaults(suiteName: "test.old.\(UUID().uuidString)")!
        d.set("http://192.168.1.20:8790", forKey: "tachyon.server") // what an older version stored
        XCTAssertEqual(AppSettings(defaults: d).knownServers, ["http://192.168.1.20:8790"])
    }

    func testServersJoinTheListOnceAndKeepTheirOwnProfile() {
        let s = settings()
        s.serverURL = "http://a:8790"
        s.serverURL = "https://b.example.com"
        s.serverURL = "http://a:8790"
        XCTAssertEqual(s.knownServers, ["http://a:8790", "https://b.example.com"])
        s.setProfileId("p1", for: "http://a:8790")
        XCTAssertEqual(s.profileId(for: "http://a:8790"), "p1")
        XCTAssertNil(s.profileId(for: "https://b.example.com"))
    }

    func testForgettingOneLeavesTheOthers() {
        let s = settings()
        s.serverURL = "http://a:8790"
        s.serverURL = "http://b:8790"
        s.forgetServer("http://b:8790")
        XCTAssertEqual(s.knownServers, ["http://a:8790"])
        XCTAssertNil(s.serverURL)
        XCTAssertEqual(ServerList.label("https://tv.example.com/"), "tv.example.com")
    }
}

final class ResumeWatchTests: XCTestCase {
    func testAPlayerThatMovesIsLeftAlone() {
        XCTAssertEqual(ResumeWatch.next(elapsed: 30, moved: true, nudged: false), .wait)
    }

    func testFiveSecondsWithoutMovingNudgesOnce() {
        XCTAssertEqual(ResumeWatch.next(elapsed: 4, moved: false, nudged: false), .wait)
        XCTAssertEqual(ResumeWatch.next(elapsed: 5, moved: false, nudged: false), .nudge)
        XCTAssertEqual(ResumeWatch.next(elapsed: 6, moved: false, nudged: true), .wait)
    }

    func testTwelveSecondsWithoutMovingOpensTheStreamAgain() {
        XCTAssertEqual(ResumeWatch.next(elapsed: 12, moved: false, nudged: true), .reopen)
        XCTAssertEqual(ResumeWatch.next(elapsed: 12, moved: false, nudged: false), .reopen)
    }
}
