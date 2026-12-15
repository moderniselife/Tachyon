import XCTest
import TachyonKit

private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
    try JSONDecoder().decode(type, from: Data(json.utf8))
}

/// The page for a title the library doesn't have (`GET /tmdb/{movie|tv}/{id}`), the facts block, and the
/// episodes a show's request list carries.
final class PreviewTests: XCTestCase {
    private let full = #"""
    {"mediaType":"tv","tmdbId":1396,"titleId":null,"title":"Breaking Bad","originalTitle":null,"year":2008,
     "overview":"A teacher turns to crime.","genres":["Drama","Crime"],"runtimeMs":2820000,"firstAired":"2008-01-20","lastAired":"2013-09-29",
     "seasonCount":5,"episodeCount":62,"rating":8.9,"ratings":{"tmdb":8.9},"certifications":{"GB":"18","US":"TV-MA"},"keywords":["drug"],
     "poster":"https://image.tmdb.org/t/p/w500/p.jpg","backdrop":"https://image.tmdb.org/t/p/w1280/b.jpg","logo":null,
     "cast":[{"personId":null,"name":"Bryan Cranston","photo":"https://image.tmdb.org/t/p/w185/c.jpg","character":"Walter White","job":null}],
     "crew":[{"personId":null,"name":"Vince Gilligan","photo":null,"character":null,"job":"Creator"}],
     "trailers":[{"key":"clip1","name":"Clip","type":"Clip"},{"key":"trail1","name":"Trailer","type":"Trailer"}],
     "facts":{"tagline":"Change the equation.","status":"Ended","networks":["AMC"],"studios":["Sony"],"originalLanguage":"en",
              "spokenLanguages":["en","es"],"countries":["US"],"imdbId":"tt0903747","tmdbId":1396},
     "seasons":[{"number":1,"name":"Season 1","overview":null,"airDate":"2008-01-20","episodeCount":7,"poster":null}],
     "moreLikeThis":[{"mediaType":"tv","tmdbId":60059,"title":"Better Call Saul","year":2015,"poster":null,"titleId":"t9"}]}
    """#

    func testDecodesTheWholePage() throws {
        let p = try decode(TmdbTitle.self, full)
        XCTAssertTrue(p.isShow)
        XCTAssertNil(p.titleId)
        XCTAssertEqual(p.genres, ["Drama", "Crime"])
        XCTAssertEqual(p.cast.first?.subtitle, "Walter White")
        XCTAssertEqual(p.crew.first?.subtitle, "Creator")
        XCTAssertEqual(p.seasons.first?.title, "Season 1")
        XCTAssertEqual(p.seasons.first?.episodeCount, 7)
        XCTAssertEqual(p.moreLikeThis.first?.titleId, "t9")
        XCTAssertEqual(p.facts.tagline, "Change the equation.")
        XCTAssertEqual(p.facts.imdbId, "tt0903747")
    }

    func testMissingKeysDoNotThrow() throws {
        let p = try decode(TmdbTitle.self, #"{"tmdbId": 5, "title": "Four Rooms"}"#)
        XCTAssertEqual(p.mediaType, "movie")
        XCTAssertTrue(p.genres.isEmpty)
        XCTAssertTrue(p.cast.isEmpty)
        XCTAssertTrue(p.seasons.isEmpty)
        XCTAssertTrue(p.moreLikeThis.isEmpty)
        XCTAssertTrue(p.certifications.isEmpty)
        XCTAssertNil(p.poster)
        XCTAssertNil(p.trailerKey)
        XCTAssertEqual(p.facts.tmdbId, 5)
        XCTAssertTrue(p.facts.aboutRows().isEmpty)
        XCTAssertEqual(p.metaLine(region: "US"), "")
    }

    func testLibraryTitleIdIsKept() throws {
        let p = try decode(TmdbTitle.self, #"{"mediaType":"movie","tmdbId":5,"titleId":"t42","title":"Four Rooms"}"#)
        XCTAssertEqual(p.titleId, "t42")
    }

    func testMetaLineAndCertification() throws {
        let p = try decode(TmdbTitle.self, full)
        XCTAssertEqual(p.certification(region: "GB"), "18")
        XCTAssertEqual(p.certification(region: "FR"), "TV-MA", "the US rating when there is none for the country")
        XCTAssertEqual(p.metaLine(region: "US"), "2008\u{2013}2013 \u{00B7} TV-MA \u{00B7} 47m \u{00B7} 5 seasons \u{00B7} \u{2605} 8.9")
        let film = try decode(TmdbTitle.self, #"{"mediaType":"movie","tmdbId":1,"title":"Rio","year":2011,"runtimeMs":5400000,"certifications":{"DE":"6"},"rating":6.9}"#)
        XCTAssertEqual(film.certification(region: "US"), "6", "any rating when neither the country's nor the US one exists")
        XCTAssertEqual(film.metaLine(region: nil), "2011 \u{00B7} 6 \u{00B7} 1h 30m \u{00B7} \u{2605} 6.9")
    }

    func testTrailerPrefersAnActualTrailer() throws {
        XCTAssertEqual(try decode(TmdbTitle.self, full).trailerKey, "trail1")
        let only = try decode(TmdbTitle.self, #"{"tmdbId":1,"trailers":[{"key":"t","name":null,"type":null}]}"#)
        XCTAssertEqual(only.trailerKey, "t")
    }

    func testChartItemKeepsWhatTheListAndTrailerNeed() throws {
        let item = try decode(TmdbTitle.self, full).chartItem(requested: "others")
        XCTAssertEqual(item.mediaType, "tv")
        XCTAssertEqual(item.tmdbId, 1396)
        XCTAssertEqual(item.requested, "others")
        XCTAssertEqual(ChartRequestState(item).primary, "Requested \u{00B7} Notify me")
    }

    func testAboutRowsUseWordsForCodes() throws {
        let en = Locale(identifier: "en_US")
        let rows = try decode(TmdbTitle.self, full).facts.aboutRows(locale: en)
        XCTAssertEqual(rows.map(\.label), ["Status", "Network", "Studio", "Original language", "Language", "Country", "IMDb"])
        XCTAssertEqual(rows.first { $0.label == "Original language" }?.value, "English")
        XCTAssertEqual(rows.first { $0.label == "Language" }?.value, "Spanish")
        XCTAssertEqual(rows.first { $0.label == "Country" }?.value, "United States")
        XCTAssertEqual(rows.last?.value, "tt0903747")
        XCTAssertEqual(TitleFacts.languageName("zz-not-real-code", locale: en).isEmpty, false)
    }

    func testFactsOnTitleDetailAndAnOlderServer() throws {
        let with = try decode(TitleDetail.self, Fixtures.titleDetail.replacingOccurrences(
            of: #""seasons":["#, with: #""facts":{"tagline":"Same office.","status":"Ended","countries":["US"],"imdbId":"tt0386676"},"seasons":["#))
        XCTAssertEqual(with.facts?.tagline, "Same office.")
        XCTAssertEqual(with.facts?.status, "Ended")
        XCTAssertEqual(with.facts?.countries, ["US"])
        XCTAssertEqual(with.facts?.networks, [])
        XCTAssertNil(with.facts?.originalLanguage)
        XCTAssertNil(try decode(TitleDetail.self, Fixtures.titleDetail).facts)
    }

    func testEmptyFactsTextCountsAsNothing() throws {
        let f = try decode(TitleFacts.self, #"{"tagline":"","status":"","networks":[],"imdbId":""}"#)
        XCTAssertNil(f.tagline)
        XCTAssertNil(f.status)
        XCTAssertTrue(f.aboutRows().isEmpty)
    }

    func testShowSeasonsListEpisodesAndWhatIsRequested() throws {
        let r = try decode(MissingReport.self, #"""
        {"tmdbId": 1396, "seasons": [{"number": 1, "name": "Season 1", "episodeCount": 2, "haveCount": 0, "wholeSeasonMissing": true,
           "missing": [{"episode": 1, "name": "Pilot", "airDate": "2008-01-20", "still": "https://image.tmdb.org/t/p/w300/a.jpg"},
                       {"episode": 2, "name": null, "airDate": null, "still": null}]}],
         "upcomingSeasons": [], "requested": {"all": false, "seasons": [3], "episodes": [{"season": 1, "episode": 2}]}}
        """#)
        XCTAssertEqual(r.episodes(ofSeason: 1).map(\.episode), [1, 2])
        XCTAssertEqual(r.episodes(ofSeason: 1).first?.name, "Pilot")
        XCTAssertTrue(r.episodes(ofSeason: 9).isEmpty)
        XCTAssertTrue(r.isRequested(season: 1, episode: 2))
        XCTAssertFalse(r.isRequested(season: 1, episode: 1))
        XCTAssertTrue(r.isRequested(season: 3, episode: 4), "a requested season covers its episodes")
        XCTAssertFalse(r.isRequested(1))
    }

    func testOlderReportsStillDecode() throws {
        let r = try decode(MissingReport.self, #"""
        {"tmdbId": 7, "seasons": [{"number": 1, "name": null, "episodeCount": 8, "haveCount": 3, "wholeSeasonMissing": false}],
         "upcomingSeasons": [], "requested": {"all": true, "seasons": []}}
        """#)
        XCTAssertTrue(r.episodes(ofSeason: 1).isEmpty)
        XCTAssertTrue(r.requested.episodes.isEmpty)
        XCTAssertTrue(r.isRequested(season: 1, episode: 1), "the whole show is requested")
    }

    func testWhoRequested() {
        XCTAssertNil(TmdbRequests.requested(mine: []))
        XCTAssertEqual(TmdbRequests.requested(mine: [false, true]), "mine")
        XCTAssertEqual(TmdbRequests.requested(mine: [false]), "others")
    }
}
