import XCTest
import Compression
import TachyonKit

final class EpubTests: XCTestCase {
    /// A zip with the given files; every second one is deflated, the others stored.
    private func zip(_ files: [(String, String)]) -> Data {
        var out = Data(), central = Data()
        func le16(_ v: Int) -> [UInt8] { [UInt8(v & 255), UInt8((v >> 8) & 255)] }
        func le32(_ v: Int) -> [UInt8] { le16(v & 0xFFFF) + le16((v >> 16) & 0xFFFF) }
        for (i, f) in files.enumerated() {
            let name = Array(f.0.utf8), raw = Array(f.1.utf8)
            var body = raw, method = 0
            if i % 2 == 1 {
                var dst = [UInt8](repeating: 0, count: raw.count + 64)
                let n = compression_encode_buffer(&dst, dst.count, raw, raw.count, nil, COMPRESSION_ZLIB)
                body = Array(dst[0..<n]); method = 8
            }
            let offset = out.count
            var local = [UInt8]()
            local += le32(0x0403_4B50); local += le16(20); local += le16(0); local += le16(method)
            local += le16(0); local += le16(0); local += le32(0)
            local += le32(body.count); local += le32(raw.count); local += le16(name.count); local += le16(0)
            out.append(contentsOf: local); out.append(contentsOf: name); out.append(contentsOf: body)
            var cd = [UInt8]()
            cd += le32(0x0201_4B50); cd += le16(20); cd += le16(20); cd += le16(0); cd += le16(method)
            cd += le16(0); cd += le16(0); cd += le32(0)
            cd += le32(body.count); cd += le32(raw.count); cd += le16(name.count)
            cd += le16(0); cd += le16(0); cd += le16(0); cd += le16(0); cd += le32(0); cd += le32(offset)
            central.append(contentsOf: cd); central.append(contentsOf: name)
        }
        let cdOffset = out.count
        out.append(central)
        var end = [UInt8]()
        end += le32(0x0605_4B50); end += le16(0); end += le16(0); end += le16(files.count); end += le16(files.count)
        end += le32(central.count); end += le32(cdOffset); end += le16(0)
        out.append(contentsOf: end)
        return out
    }

    private let container = #"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#

    func testReadsStoredAndDeflatedFiles() throws {
        let long = String(repeating: "chapter text ", count: 200)
        let z = try ZipArchive(data: zip([("a.txt", "one"), ("b.txt", long), ("c d.txt", "three")]))
        XCTAssertEqual(z.read("a.txt").map { String(decoding: $0, as: UTF8.self) }, "one")
        XCTAssertEqual(z.read("b.txt").map { String(decoding: $0, as: UTF8.self) }, long)
        XCTAssertEqual(z.read("c%20d.txt").map { String(decoding: $0, as: UTF8.self) }, "three")
        XCTAssertNil(z.read("missing"))
        XCTAssertThrowsError(try ZipArchive(data: Data("not a zip at all, not even close".utf8)))
    }

    func testSpineAndNavigationContents() throws {
        let opf = #"<package xmlns="http://www.idpf.org/2007/opf"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>A Tale</dc:title></metadata><manifest><item id="n" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="c1" href="text/one.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="text/two.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>"#
        let nav = #"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc"><ol><li><a href="text/one.xhtml">One&nbsp;</a><ol><li><a href="text/one.xhtml#s2">Section</a></li></ol></li><li><a href="text/two.xhtml">Two</a></li></ol></nav></body></html>"#
        let book = try EpubPackage(data: zip([
            ("META-INF/container.xml", container), ("OEBPS/content.opf", opf), ("OEBPS/nav.xhtml", nav),
            ("OEBPS/text/one.xhtml", "<p>1</p>"), ("OEBPS/text/two.xhtml", "<p>2</p>"),
        ]))
        XCTAssertEqual(book.title, "A Tale")
        XCTAssertEqual(book.spine, ["OEBPS/text/one.xhtml", "OEBPS/text/two.xhtml"])
        XCTAssertEqual(book.toc.map(\.label), ["One", "Section", "Two"])
        XCTAssertEqual(book.toc.map(\.depth), [0, 1, 0])
        XCTAssertEqual(book.toc[1].fragment, "s2")
        XCTAssertEqual(book.index(of: "OEBPS/text/two.xhtml"), 1)
    }

    func testFallsBackToNcxThenToParts() throws {
        let opf = #"<package xmlns="http://www.idpf.org/2007/opf"><manifest><item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/><item id="a" href="a.html" media-type="application/xhtml+xml"/></manifest><spine toc="ncx"><itemref idref="a"/></spine></package>"#
        let ncx = #"<ncx><navMap><navPoint><navLabel><text>Start</text></navLabel><content src="a.html"/></navPoint></navMap></ncx>"#
        let withNcx = try EpubPackage(data: zip([("META-INF/container.xml", container), ("OEBPS/content.opf", opf), ("OEBPS/toc.ncx", ncx), ("OEBPS/a.html", "x")]))
        XCTAssertEqual(withNcx.toc.map(\.label), ["Start"])
        let bare = try EpubPackage(data: zip([("META-INF/container.xml", container), ("OEBPS/content.opf", opf), ("OEBPS/a.html", "x")]))
        XCTAssertEqual(bare.toc.map(\.label), ["Part 1"])
    }

    func testPathsAndPositions() {
        XCTAssertEqual(EpubPackage.resolve("OEBPS/text", "../img/a%20b.png"), "OEBPS/img/a b.png")
        XCTAssertEqual(EpubPackage.resolve("", "./x.html#frag"), "x.html")
        XCTAssertEqual(EpubPosition.decode(EpubPosition.encode(chapter: 3, fraction: 0.25), percent: 0, chapters: 10), .init(chapter: 3, fraction: 0.25))
        XCTAssertEqual(EpubPosition.decode("epubcfi(/6/14[ch7]!/4/2/1:0)", percent: 0.7, chapters: 10), .init(chapter: 6, fraction: 0))
        let p = EpubPosition.decode("something else", percent: 0.55, chapters: 10)
        XCTAssertEqual(p.chapter, 5)
        XCTAssertEqual(p.fraction, 0.5, accuracy: 0.001)
        XCTAssertEqual(EpubPosition.decode(nil, percent: 0, chapters: 10), .init(chapter: 0, fraction: 0))
        XCTAssertEqual(EpubPosition.percent(chapter: 3, fraction: 0.5, chapters: 10), 0.35, accuracy: 0.0001)
    }
}
