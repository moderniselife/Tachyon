#if os(iOS)
import XCTest
import SwiftUI
import UIKit
import TachyonKit
@testable import Tachyon

/// Rotates the app over and over so the workflow can watch the simulator's backboardd grow.
/// Each test prints "ROTATE <epoch> <phase>" lines to line up with the memory samples.
@MainActor
final class RotationReproTests: XCTestCase {
    private var scene: UIWindowScene? { UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first }

    private func mark(_ text: String) { print("ROTATE \(Int(Date().timeIntervalSince1970)) \(text)") }

    private func rotate(_ name: String, window: UIWindow) async throws {
        let scene = try XCTUnwrap(scene)
        mark("\(name) idle")
        try await Task.sleep(for: .seconds(8))
        for i in 1...20 {
            let mask: UIInterfaceOrientationMask = i % 2 == 1 ? .landscapeRight : .portrait
            window.rootViewController?.setNeedsUpdateOfSupportedInterfaceOrientations()
            scene.requestGeometryUpdate(.iOS(interfaceOrientations: mask)) { self.mark("\(name) refused: \($0)") }
            try await Task.sleep(for: .seconds(1.5))
            mark("\(name) turn \(i) size \(Int(window.bounds.width))x\(Int(window.bounds.height))")
        }
        try await Task.sleep(for: .seconds(8))
        mark("\(name) done")
    }

    private func run<V: View>(_ name: String, @ViewBuilder _ view: () -> V) async throws {
        let app = Snapshotter.makeModel()
        let root = view()
            .environment(app)
            .modifier(OfflineEnvironment(app: app))
            .tint(app.accentColor)
            .preferredColorScheme(.dark)
        let window = UIWindow(windowScene: try XCTUnwrap(scene))
        window.windowLevel = .alert + 1
        window.rootViewController = UIHostingController(rootView: root)
        window.makeKeyAndVisible()
        try await rotate(name, window: window)
        window.isHidden = true
        window.rootViewController = nil
    }

    /// Nothing of ours but the launched app and an empty window.
    func test1Blank() async throws { try await run("blank") { Color.black.ignoresSafeArea() } }
    /// The system tab bar with empty pages.
    func test2Tabs() async throws {
        try await run("tabs") {
            TabView {
                Color.black.tabItem { Label("A", systemImage: "house") }
                Color.black.tabItem { Label("B", systemImage: "tv") }
            }
        }
    }
    /// The real signed-in app with fake data.
    func test3Shell() async throws { try await run("shell") { MainShell() } }
}
#endif
