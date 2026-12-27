import XCTest
import SwiftUI
import AVFoundation
@testable import Tachyon

/// Renders key screens with fake data and writes PNGs to $SNAPSHOT_DIR (see ci.yml, artifact "apple-snapshots").
@MainActor
final class UISnapshotTests: XCTestCase {
    private let phone = CGSize(width: 402, height: 874)

    func testRankNumerals() async throws {
        try await Snapshotter.capture("ios-rank-numerals", size: CGSize(width: 402, height: 260), settle: 1, test: self) {
            HStack(spacing: 12) {
                ForEach([1, 4, 10], id: \.self) { RankNumeral(n: $0, height: 150) }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Palette.bg)
        }
    }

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

    // MARK: iPhone Duo (foldable): outer display compact, inner display regular width

    /// Outer display, 5.4": compact width, the phone layout.
    private let duoOuter = CGSize(width: 375, height: 812)
    private let duoOuterLandscape = CGSize(width: 812, height: 375)
    /// Inner display, 7.6": regular width and height, close to an iPad mini in portrait.
    private let duoInner = CGSize(width: 704, height: 944)

    func testDuoOuterHome() async throws {
        try await Snapshotter.capture("duo-outer-home", size: duoOuter, regular: false, test: self) { HomeView() }
    }

    func testDuoInnerHome() async throws {
        try await Snapshotter.capture("duo-inner-home", size: duoInner, regular: true, test: self) { HomeView() }
    }

    func testDuoOuterTitle() async throws {
        try await Snapshotter.capture("duo-outer-title", size: duoOuter, regular: false, test: self) {
            NavigationStack { TitleView(id: "show1") }
        }
    }

    func testDuoInnerTitle() async throws {
        try await Snapshotter.capture("duo-inner-title", size: duoInner, regular: true, test: self) {
            NavigationStack { TitleView(id: "show1") }
        }
    }

    private func previewController() -> PlaybackController {
        let controller = PlaybackController()
        controller.phase = .playing
        controller.title = "Northern Lights"
        controller.subtitle = "S01 E03"
        controller.currentSeconds = 754
        controller.durationSeconds = 2520
        controller.isPlaying = true
        return controller
    }

    func testDuoOuterPlayer() async throws {
        try await Snapshotter.capture("duo-outer-player", size: duoOuterLandscape, regular: false, settle: 1.5, test: self) {
            PlayerScreen(titleId: "ep3", preview: previewController())
        }
    }

    func testDuoInnerPlayer() async throws {
        try await Snapshotter.capture("duo-inner-player", size: duoInner, regular: true, settle: 1.5, test: self) {
            PlayerScreen(titleId: "ep3", preview: previewController())
        }
    }

    /// Half-folded: video on the top half, controls on the bottom half.
    func testDuoInnerPlayerTabletop() async throws {
        try await Snapshotter.capture("duo-inner-player-tabletop", size: duoInner, regular: true, settle: 1.5, test: self) {
            PlayerScreen(titleId: "ep3", preview: previewController())
                .environment(\.foldPosture, .tabletop)
        }
    }

    /// Folding and unfolding (size class and window size change) and a tabletop pose must not recreate
    /// the player screen: it stays on screen once, and keeps the same controller and AVPlayer.
    func testPlayerSurvivesFoldAndUnfold() async throws {
        let app = Snapshotter.makeModel()
        let controller = previewController()
        let player = controller.player
        let box = FoldBox()
        let counter = LifecycleCounter()
        let host = UIHostingController(rootView: FoldHarness(box: box, app: app, controller: controller, counter: counter))
        let scene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow()
        window.frame = CGRect(origin: .zero, size: duoOuter)
        window.rootViewController = host
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        try await Task.sleep(nanoseconds: 500_000_000)
        XCTAssertEqual(counter.appeared, 1)

        // Unfold: regular width, bigger window.
        box.regular = true
        window.frame = CGRect(origin: .zero, size: duoInner)
        host.view.frame = window.bounds
        host.view.layoutIfNeeded()
        try await Task.sleep(nanoseconds: 500_000_000)
        // Half-fold into the tabletop pose, then back flat, then fold away again.
        box.tabletop = true
        try await Task.sleep(nanoseconds: 500_000_000)
        box.tabletop = false
        box.regular = false
        window.frame = CGRect(origin: .zero, size: duoOuter)
        host.view.frame = window.bounds
        host.view.layoutIfNeeded()
        try await Task.sleep(nanoseconds: 500_000_000)

        XCTAssertEqual(counter.appeared, 1, "the player must not be re-presented on fold or unfold")
        XCTAssertEqual(counter.disappeared, 0, "the player must not be torn down on fold or unfold")
        XCTAssertTrue(controller.player === player, "the AVPlayer must be the same instance")
        XCTAssertEqual(controller.phase, .playing)
        XCTAssertTrue(controller.isPlaying)
    }
}

@MainActor
final class FoldBox: ObservableObject {
    @Published var regular = false
    @Published var tabletop = false
}

final class LifecycleCounter {
    var appeared = 0
    var disappeared = 0
}

private struct FoldHarness: View {
    @ObservedObject var box: FoldBox
    let app: AppModel
    let controller: PlaybackController
    let counter: LifecycleCounter

    var body: some View {
        PlayerScreen(titleId: "ep3", preview: controller)
            .environment(app)
            .modifier(OfflineEnvironment(app: app))
            .environment(\.accent, app.accentColor)
            .preferredColorScheme(.dark)
            .environment(\.horizontalSizeClass, box.regular ? .regular : .compact)
            .environment(\.foldPosture, box.tabletop ? .tabletop : .flat)
            .onAppear { counter.appeared += 1 }
            .onDisappear { counter.disappeared += 1 }
    }
}
