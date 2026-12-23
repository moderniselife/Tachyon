import XCTest
import TachyonKit

final class CourseFilesTests: XCTestCase {
    func testResourceURLCarriesSignIn() {
        let client = TachyonClient(baseURL: URL(string: "https://example.test")!, token: "tok")
        let r = CourseResource(id: "31", name: "slides.pdf", url: "/api/v1/courses/812/resources/31/file")
        XCTAssertEqual(client.courseResourceURL(r)?.absoluteString, "https://example.test/api/v1/courses/812/resources/31/file?token=tok")
    }
}
