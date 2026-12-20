import XCTest
@testable import TachyonKit

final class DiagnosticsTests: XCTestCase {
    private func makeLog(cap: Int = 2000) -> (DiagnosticsLog, UserDefaults) {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("diag-\(UUID().uuidString)")
        let d = UserDefaults(suiteName: "diag-\(UUID().uuidString)")!
        return (DiagnosticsLog(directory: dir, capBytes: cap, defaults: d), d)
    }

    func testFileStaysUnderItsCapAndKeepsTheNewestLines() {
        let (log, _) = makeLog(cap: 2000)
        for i in 0..<200 {
            log.record("sample n=\(i) padding padding padding")
            if i % 10 == 0 { log.flush() }
        }
        log.flush()
        let size = (try? FileManager.default.attributesOfItem(atPath: log.fileURL.path)[.size] as? Int) ?? 0
        XCTAssertLessThanOrEqual(size, 2000)
        XCTAssertTrue(log.text().contains("n=199"))
        XCTAssertFalse(log.text().contains("n=0 "))
    }

    func testLaunchLineSaysWhenTheLastRunWasCutOffWhilePlaying() {
        let l = DiagnosticsLog.launchLine(previousState: "active", wasPlaying: true, lastMB: 812, lastSampleAgo: 300)
        XCTAssertTrue(l.contains("without a clean exit"))
        XCTAssertTrue(l.contains("playing"))
        XCTAssertTrue(l.contains("812 MB"))
        XCTAssertFalse(DiagnosticsLog.launchLine(previousState: "background", wasPlaying: false, lastMB: 90, lastSampleAgo: nil).contains("without a clean exit"))
    }

    func testLogLaunchUsesTheStateLeftByTheLastRun() {
        let (log, _) = makeLog()
        log.markState("active")
        log.noteSample(footprintMB: 1234, playing: true)
        log.logLaunch()
        XCTAssertTrue(log.text().contains("without a clean exit"))
        XCTAssertTrue(log.text().contains("1234 MB"))
    }

    func testSampleLineIsCompact() {
        let s = DiagnosticsSample(footprintMB: 700, pressure: "normal", thermal: "fair", lowPower: false, width: 1920, height: 1080,
                                  codec: "hevc", hdr: "yes", mode: "Transcode (HLS)", bitrateKbps: 8000, controlsShown: true,
                                  subtitlesOn: false, pipActive: false, playing: true, episodeCount: 3)
        XCTAssertTrue(s.line.contains("mem=700MB"))
        XCTAssertTrue(s.line.contains("video=1920x1080"))
        XCTAssertTrue(s.line.contains("mode=Transcode_(HLS)"))
        XCTAssertTrue(s.line.contains("episodes=3"))
        XCTAssertLessThan(s.line.count, 400)
    }

    func testReportMessageKeepsWhatThePersonTypedAndStaysUnderTheLimit() {
        let (log, _) = makeLog()
        log.record("launch previous run ended without a clean exit")
        for i in 0..<100 { log.record("sample mem=\(i)MB pressure=normal thermal=nominal") }
        let typed = String(repeating: "a", count: 1500)
        let out = log.attaching(to: typed, limit: 2000)!
        XCTAssertTrue(out.hasPrefix(typed))
        XCTAssertLessThanOrEqual(out.count, 2000)
        XCTAssertTrue(out.contains("without a clean exit"))
        XCTAssertEqual(log.attaching(to: "hi", limit: 2000)!.hasPrefix("hi"), true)
    }

    func testMetricKitPayloadsRotate() {
        let (log, _) = makeLog()
        for i in 0..<5 { log.saveMetricKit(kind: "diagnostics", json: Data("{\"n\":\(i)}".utf8), keep: 3, at: Date(timeIntervalSince1970: Double(1000 + i))) }
        XCTAssertEqual(log.metricKitFiles().count, 3)
        XCTAssertTrue(log.metricKitFiles().last!.lastPathComponent.contains("1004"))
    }

    func testExportHoldsLogAndPayloads() throws {
        let (log, _) = makeLog()
        log.record("sample mem=1MB")
        log.saveMetricKit(kind: "metrics", json: Data("{\"a\":1}".utf8), keep: 1)
        let url = try log.exportFile(app: "1.0", system: "iOS", device: "iPhone")
        let s = try String(contentsOf: url, encoding: .utf8)
        XCTAssertTrue(s.contains("sample mem=1MB"))
        XCTAssertTrue(s.contains("{\"a\":1}"))
    }

    func testFootprintIsReadable() {
        XCTAssertNotNil(DeviceStats.footprintMB())
    }
}
