import XCTest
import SwiftUI
import AVFoundation
@testable import Tachyon

/// Renders key screens with fake data and writes PNGs to $SNAPSHOT_DIR (see ci.yml, artifact "apple-snapshots").
@MainActor
final class UISnapshotTests: XCTestCase {
    private let phone = CGSize(width: 402, height: 874)

    func testHome() async throws {
        try await Snapshotter.capture("ios-home", size: phone, test: self) { HomeView() }
    }

    func testTitleShow() async throws {
        try await Snapshotter.capture("ios-title-show", size: phone, test: self) {
            NavigationStack { TitleView(id: "show1") }
        }
    }

    func testPlayerChrome() async throws {
        let controller = PlaybackController()
        controller.phase = .playing
        controller.title = "Northern Lights"
        controller.subtitle = "S01 E03"
        controller.currentSeconds = 754
        controller.durationSeconds = 2520
        controller.isPlaying = true
        try await Snapshotter.capture("ios-player", size: CGSize(width: 874, height: 402), settle: 1.5, test: self) {
            PlayerScreen(titleId: "ep3", preview: controller)
        }
    }
}
