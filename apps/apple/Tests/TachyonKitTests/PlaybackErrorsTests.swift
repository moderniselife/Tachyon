import XCTest
@testable import TachyonKit

final class PlaybackErrorsTests: XCTestCase {
    private func error(_ code: String, _ message: String, status: Int = 400) -> ApiError {
        ApiError(status: status, code: code, message: message)
    }

    func testKnownCodesUseTheServersWords() {
        XCTAssertEqual(error("channel_unavailable", "This channel isn't available right now", status: 424).playbackKind,
                       .channelUnavailable("This channel isn't available right now"))
        XCTAssertEqual(error("title_missing", "This title isn't in the library any more", status: 404).playbackKind,
                       .titleMissing("This title isn't in the library any more"))
        XCTAssertEqual(error("stream_stopped", "Server maintenance, back in 10 minutes", status: 410).playbackKind,
                       .streamStopped("Server maintenance, back in 10 minutes"))
    }

    func testABlankMessageFallsBackToTheDocumentedWords() {
        XCTAssertEqual(error("stream_stopped", "  ", status: 410).playbackKind, .streamStopped("This stream was stopped by the server"))
        XCTAssertEqual(error("channel_unavailable", "").playbackKind, .channelUnavailable("This channel isn't available right now"))
        XCTAssertEqual(error("title_missing", "").playbackKind, .titleMissing("This title isn't in the library any more"))
    }

    func testUnknownCodesAreLeftAlone() {
        XCTAssertEqual(error("something_new", "Hi", status: 500).playbackKind, .other)
        XCTAssertFalse(error("not_found", "x", status: 404).isStreamStopped)
        XCTAssertTrue(error("stream_stopped", "", status: 410).isStreamStopped)
    }

    func testTheSlowStartWordsMatchTheDocs() {
        XCTAssertEqual(StartNotice.first, "Still starting. This can take up to a minute on a slow connection.")
        XCTAssertEqual(StartNotice.firstAfter, 5)
        XCTAssertEqual(StartNotice.secondAfter, 20)
    }
}
