import XCTest
import TachyonKit

final class RichTextTests: XCTestCase {
    private func decode<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
        try JSONDecoder().decode(T.self, from: Data(json.utf8))
    }

    func testBlocksDecodeAndUnknownTypesSurvive() throws {
        let blocks = try decode([RichBlock].self, #"""
        [{"type":"heading","level":2,"spans":[{"text":"Hi"}]},
         {"type":"paragraph","spans":[{"text":"A "},{"text":"bold","bold":true},{"text":" site","href":"https://example.com/x"}]},
         {"type":"list","ordered":true,"start":3,"items":[[{"text":"a","italic":true}]]},
         {"type":"hologram","spans":[{"text":"?"}],"future":1}]
        """#)
        XCTAssertEqual(blocks.count, 4)
        XCTAssertEqual(blocks[0].level, 2)
        XCTAssertTrue(blocks[1].spans[1].bold)
        XCTAssertEqual(blocks[2].start, 3)
        XCTAssertTrue(blocks[2].items[0][0].italic)
        XCTAssertEqual(blocks[3].type, "hologram")
    }

    func testDetailsDecodeWithAndWithoutTheRichField() throws {
        let d = try decode(TitleDetail.self, Fixtures.titleDetail)
        XCTAssertNil(d.overviewRich)
        let rich = Fixtures.titleDetail.replacingOccurrences(of: "\"overview\":\"A mockumentary.\"", with: "\"overviewRich\":[{\"type\":\"paragraph\",\"spans\":[{\"text\":\"x\",\"bold\":true}]}],\"overview\":\"A mockumentary.\"")
        let r = try decode(TitleDetail.self, rich)
        XCTAssertEqual(r.overviewRich?.first?.spans.first?.text, "x")
        // a malformed rich field never costs the page
        let bad = Fixtures.titleDetail.replacingOccurrences(of: "\"overview\":\"A mockumentary.\"", with: "\"overviewRich\":\"nope\",\"overview\":\"A mockumentary.\"")
        XCTAssertNil(try decode(TitleDetail.self, bad).overviewRich)
    }

    func testOnlyHttpAndHttpsOpen() {
        for ok in ["http://example.com", "https://example.com/a?b=c#d", "HTTPS://EXAMPLE.COM"] {
            XCTAssertNotNil(RichText.safeLink(ok), ok)
        }
        for bad in ["", "javascript:alert(1)", "java\tscript:x", "data:text/html,x", "file:///etc/passwd", "/relative", "//evil.example",
                    "mailto:a@b.c", "https://", "https://u:p@example.com", "https://a b", "https://x.example/\"y"] {
            XCTAssertNil(RichText.safeLink(bad), bad)
        }
        XCTAssertNil(RichText.safeLink(nil))
        XCTAssertNil(RichText.safeLink("https://example.com/" + String(repeating: "a", count: 3000)))
    }

    func testSpansBecomeStyledTextWithSafeLinksOnly() {
        let spans = [
            RichSpan(text: "Plain "), RichSpan(text: "bold", bold: true), RichSpan(text: " "),
            RichSpan(text: "site", href: "https://example.com/x"), RichSpan(text: " bad", href: "javascript:alert(1)"),
        ]
        let a = RichText.attributed(spans)
        XCTAssertEqual(String(a.characters), "Plain bold site bad")
        let links = a.runs.compactMap(\.link)
        XCTAssertEqual(links, [URL(string: "https://example.com/x")!])
        XCTAssertTrue(a.runs.contains { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true })
        XCTAssertEqual(RichText.links([RichBlock(type: "paragraph", spans: spans)]), [URL(string: "https://example.com/x")!])
    }
}
