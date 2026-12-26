import XCTest

/// Drawing rules that only fail on a real iPhone, so they are checked in the source
/// (docs/apple-rendering.md).
final class RenderingRulesTests: XCTestCase {
    func testNoStackedShadows() throws {
        let apple = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        let files = try XCTUnwrap(FileManager.default.enumerator(at: apple, includingPropertiesForKeys: nil))
        var checked = 0
        var found: [String] = []
        for case let file as URL in files where file.pathExtension == "swift" && !file.path.contains("/Tests/") {
            checked += 1
            var previousWasShadow = false
            let lines = try String(contentsOf: file, encoding: .utf8).components(separatedBy: "\n")
            for (i, line) in lines.enumerated() {
                let code = line.trimmingCharacters(in: .whitespaces)
                if code.isEmpty || code.hasPrefix("//") { continue }
                let isShadow = code.hasPrefix(".shadow(")
                if isShadow && previousWasShadow { found.append("\(file.lastPathComponent):\(i + 1)") }
                previousWasShadow = isShadow
            }
        }
        XCTAssertGreaterThan(checked, 20, "The sources weren't found, so nothing was checked")
        XCTAssertEqual(found, [], "Stacked shadows restart iPhones on rotation: docs/apple-rendering.md")
    }
}
