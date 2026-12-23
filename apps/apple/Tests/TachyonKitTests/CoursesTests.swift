import XCTest
import TachyonKit

final class CoursesTests: XCTestCase {
    private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
        try JSONDecoder().decode(T.self, from: Data(json.utf8))
    }

    // The example from docs/api.md ("Courses").
    private let detailJSON = """
    {
      "id": "812", "libraryId": "7", "title": "Rust for Beginners", "instructor": "Ada Lovelace", "category": "Programming",
      "art": { "poster": "/api/v1/art/9f2c", "backdrop": null, "thumb": null, "bg": "#1b2a41", "ink": "#e8eef7" },
      "sectionCount": 2, "lessonCount": 4, "completedLessons": 2, "percent": 50, "durationMs": 2400000,
      "continueLessonId": "820", "completed": false, "lastPlayedAt": "2026-03-02T19:40:11Z", "addedAt": "2026-02-11T08:00:00Z", "speed": 1.25,
      "description": "A first course in Rust.",
      "continue": { "lessonId": "820", "sectionId": "817", "sectionTitle": "Ownership", "title": "Borrowing", "index": 3, "positionMs": null, "resuming": false },
      "sections": [{
        "id": "813", "number": 1, "title": "Getting started", "lessonCount": 2, "completedLessons": 2, "percent": 100, "completed": true, "durationMs": 1200000,
        "resources": [],
        "lessons": [{
          "id": "814", "number": 1, "index": 1, "title": "Welcome", "durationMs": 600000, "positionMs": null, "watched": true, "progress": null,
          "resources": [{ "id": "31", "name": "slides.pdf", "kind": "pdf", "mime": "application/pdf", "size": 482113, "url": "/api/v1/courses/812/resources/31/file" }]
        }]
      }],
      "resources": [{ "id": "32", "name": "code.zip", "kind": "archive", "mime": "application/zip", "size": 90211, "url": "/api/v1/courses/812/resources/32/file" }]
    }
    """

    func testCourseDetailDecodes() throws {
        let d = try decode(CourseDetail.self, detailJSON)
        XCTAssertEqual(d.id, "812")
        XCTAssertEqual(d.card.title, "Rust for Beginners")
        XCTAssertEqual(d.card.instructor, "Ada Lovelace")
        XCTAssertEqual(d.card.percent, 50)
        XCTAssertEqual(d.card.speed, 1.25)
        XCTAssertEqual(d.continueLesson?.lessonId, "820")
        XCTAssertEqual(d.continueLabel, "Start course")
        XCTAssertEqual(d.continueLessonId, "820")
        XCTAssertEqual(d.sections.count, 1)
        XCTAssertEqual(d.sections[0].doneLabel, "2 of 2 done")
        XCTAssertTrue(d.sections[0].lessons[0].watched)
        XCTAssertEqual(d.sections[0].lessons[0].resources.first?.kind, "pdf")
        XCTAssertEqual(d.totalResources, 2)
        XCTAssertEqual(d.card.meta, "2 sections \u{00B7} 4 lessons \u{00B7} 40m")
    }

    func testOlderOrSparseAnswersStillDecode() throws {
        let c = try decode(CourseCard.self, ##"{"id":"1","title":"X","art":{"bg":"#000","ink":"#fff"}}"##)
        XCTAssertEqual(c.percent, 0)
        XCTAssertEqual(c.speed, 1)
        XCTAssertNil(c.progress)
        XCTAssertFalse(c.completed)
        let r = try decode(CourseResource.self, ##"{"id":"1","name":"a.bin"}"##)
        XCTAssertEqual(r.kind, "other")
        XCTAssertEqual(r.symbol, "doc")
    }

    func testContinueLabelWatchAgainAndContinue() throws {
        var json = detailJSON.replacingOccurrences(of: "\"completed\": false", with: "\"completed\": true")
        XCTAssertEqual(try decode(CourseDetail.self, json).continueLabel, "Watch again")
        json = detailJSON.replacingOccurrences(of: "\"resuming\": false", with: "\"resuming\": true")
        XCTAssertEqual(try decode(CourseDetail.self, json).continueLabel, "Continue course")
    }

    func testPageAndCategories() throws {
        let p = try decode(Page<CourseCard>.self, ##"{"items":[{"id":"1","title":"X","art":{"bg":"#000","ink":"#fff"},"percent":40}],"nextCursor":null}"##)
        XCTAssertEqual(p.items.first?.progress, 0.4)
    }

    func testLibraryKindCourses() throws {
        let l = try decode(LibraryKind.self, "\"courses\"")
        XCTAssertEqual(l, .courses)
    }

    func testSpeedHelpers() {
        XCTAssertEqual(CourseLogic.startSpeed(1.5), 1.5)
        XCTAssertEqual(CourseLogic.startSpeed(nil), 1)
        XCTAssertEqual(CourseLogic.startSpeed(9), 1)
        XCTAssertTrue(CourseLogic.speeds.contains(3))
    }

    func testSafeFileName() {
        XCTAssertEqual(CourseLogic.safeFileName("a/b.pdf"), "a-b.pdf")
        XCTAssertEqual(CourseLogic.safeFileName(".."), "file")
    }
}
