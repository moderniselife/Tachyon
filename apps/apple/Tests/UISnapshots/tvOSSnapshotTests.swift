import XCTest
import SwiftUI
@testable import Tachyon

/// Apple TV home at 1920x1080; PNGs go to $SNAPSHOT_DIR.
@MainActor
final class TVSnapshotTests: XCTestCase {
    func testHome() async throws {
        try await Snapshotter.capture("tvos-home", size: CGSize(width: 1920, height: 1080), test: self) {
            HomeView().background(Palette.night)
        }
    }
}
