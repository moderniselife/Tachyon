import XCTest
import SwiftUI
import UIKit
import TachyonKit
@testable import Tachyon

/// Serves fake JSON and generated gradient images for host "snap.local", so screens render without a server.
final class SnapshotURLProtocol: URLProtocol {
    override class func canInit(with request: URLRequest) -> Bool { request.url?.host == "snap.local" }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        guard let url = request.url else { return }
        let path = url.path
        var body = Data("{}".utf8)
        var status = 200
        var type = "application/json"
        if path.hasPrefix("/art/") {
            body = SnapshotData.gradientPNG(seed: path)
            type = "image/png"
        } else if path.hasSuffix("/home") {
            body = Data(SnapshotData.home.utf8)
        } else if path.hasSuffix("/children") {
            body = Data(SnapshotData.episodes.utf8)
        } else if path.hasSuffix("/titles/show1") {
            body = Data(SnapshotData.showDetail.utf8)
        } else {
            status = 404
        }
        let resp = HTTPURLResponse(url: url, statusCode: status, httpVersion: "HTTP/1.1", headerFields: ["Content-Type": type])!
        client?.urlProtocol(self, didReceive: resp, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: body)
        client?.urlProtocolDidFinishLoading(self)
    }

    override func stopLoading() {}
}

enum SnapshotData {
    static func art(_ name: String, bg: String) -> String {
        ##"{"poster":"/art/\##(name)-p","backdrop":"/art/\##(name)-b","thumb":"/art/\##(name)-t","bg":"\##(bg)","ink":"#F5F5F5"}"##
    }

    static func card(_ id: String, _ title: String, kind: String = "show", bg: String = "#2A3B55", meta: String = "24 eps", progress: String = "null", badge: String = "null") -> String {
        #"{"id":"\#(id)","kind":"\#(kind)","title":"\#(title)","year":2024,"badge":\#(badge),"art":\#(art(id, bg: bg)),"meta":"\#(meta)","progress":\#(progress),"playable":true}"#
    }

    static func episode(_ n: Int) -> String {
        #"{"id":"ep\#(n)","kind":"episode","title":"Episode \#(n)","year":2024,"badge":null,"art":\#(art("ep\(n)", bg: "#223344")),"meta":"42m","progress":\#(n == 2 ? "0.4" : "null"),"playable":true,"showId":"show1","showTitle":"Northern Lights","seasonNumber":1,"episodeNumber":\#(n),"absoluteNumber":null,"code":"S01 E0\#(n)","durationMs":2520000,"positionMs":null,"watched":false,"ready":true,"overview":"A fake episode used for UI snapshots."}"#
    }

    static var home: String {
        let posters = ["Atlas", "Harbor", "Ember", "Velvet", "Orbit", "Quartz"].enumerated().map {
            card("p\($0.offset)", $0.element, kind: "movie", bg: "#33284F", meta: "1h 50m")
        }.joined(separator: ",")
        let cont = (1...4).map(episode).joined(separator: ",")
        return #"""
        {"hero":{"id":"show1","kind":"show","title":"Northern Lights","year":2024,"badge":"new-episode","art":\#(art("show1", bg: "#1D2B4A")),"meta":"2 seasons","progress":null,"playable":true,
                 "overview":"A quiet town, a strange sky, and a secret that refuses to stay buried.","label":"New episode","next":\#(episode(3))},
         "rows":[{"id":"continue","title":"Continue watching","style":"landscape","items":[\#(cont)]},
                 {"id":"recent","title":"Recently added","style":"poster","items":[\#(posters)]}]}
        """#
    }

    static var episodes: String { "[" + (1...6).map(episode).joined(separator: ",") + "]" }

    static var showDetail: String {
        let c = card("show1", "Northern Lights", bg: "#1D2B4A", meta: "2 seasons", badge: "\"binge-ready\"")
        let seasons = (1...2).map {
            #"{"id":"season\#($0)","kind":"season","title":"Season \#($0)","year":2024,"badge":null,"art":\#(art("season\($0)", bg: "#1D2B4A")),"meta":"6 eps","progress":null,"playable":true,"number":\#($0)}"#
        }.joined(separator: ",")
        // TitleDetail reads the card fields and the detail fields from the same object.
        let base = String(c.dropLast())
        return base + #","overview":"A quiet town, a strange sky, and a secret that refuses to stay buried.","genres":["Drama","Mystery"],"runtimeMs":2520000,"seasonCount":2,"episodeCount":12,"readyCount":12,"tags":[],"next":\#(episode(3)),"seasons":[\#(seasons)],"inWatchlist":true,"favorite":false,"rating":8.4}"#
    }

    static func gradientPNG(seed: String) -> Data {
        let h = abs(seed.hashValue % 360)
        let top = UIColor(hue: CGFloat(h) / 360, saturation: 0.55, brightness: 0.75, alpha: 1)
        let bottom = UIColor(hue: CGFloat((h + 40) % 360) / 360, saturation: 0.7, brightness: 0.25, alpha: 1)
        let size = CGSize(width: 480, height: 270)
        let img = UIGraphicsImageRenderer(size: size).image { ctx in
            let colors = [top.cgColor, bottom.cgColor] as CFArray
            let g = CGGradient(colorsSpace: CGColorSpaceCreateDeviceRGB(), colors: colors, locations: [0, 1])!
            ctx.cgContext.drawLinearGradient(g, start: .zero, end: CGPoint(x: size.width, y: size.height), options: [])
        }
        return img.pngData() ?? Data()
    }
}

@MainActor
enum Snapshotter {
    static func makeModel() -> AppModel {
        URLProtocol.registerClass(SnapshotURLProtocol.self)
        let cfg = URLSessionConfiguration.ephemeral
        cfg.protocolClasses = [SnapshotURLProtocol.self]
        let app = AppModel()
        app.client = TachyonClient(baseURL: URL(string: "http://snap.local")!, token: "tok", profileId: nil, session: URLSession(configuration: cfg))
        app.phase = .ready
        return app
    }

    static var outputDir: URL {
        let path = ProcessInfo.processInfo.environment["SNAPSHOT_DIR"] ?? NSTemporaryDirectory()
        let url = URL(fileURLWithPath: path, isDirectory: true)
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    /// Hosts `view` in a window of `size`, lets layout and image loads settle, and saves a PNG.
    @MainActor
    /// `regular` forces the horizontal size class (true: regular, like an iPad or a foldable's inner
    /// display; false: compact). A test window cannot change the simulator's own size class.
    static func capture<V: View>(_ name: String, size: CGSize, regular: Bool? = nil, settle: TimeInterval = 3, test: XCTestCase, @ViewBuilder _ view: () -> V) async throws {
        let app = makeModel()
        #if os(iOS)
        Metrics.regularWidthOverride = regular
        defer { Metrics.regularWidthOverride = nil }
        #endif
        let root = view()
            .modifier(SizeClassOverride(regular: regular))
            .environment(app)
            .modifier(OfflineEnvironment(app: app))
            .environment(\.accent, app.accentColor)
            .tint(app.accentColor)
            .preferredColorScheme(.dark)
        let host = UIHostingController(rootView: root)
        #if os(iOS)
        if let regular { host.traitOverrides.horizontalSizeClass = regular ? .regular : .compact }
        #endif
        // A window has to belong to the app's scene to be drawn at all; a bare UIWindow renders blank.
        let scene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow()
        window.frame = CGRect(origin: .zero, size: size)
        window.windowLevel = .alert + 1
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.frame = window.bounds
        host.view.layoutIfNeeded()
        try await Task.sleep(nanoseconds: UInt64(settle * 1_000_000_000))
        host.view.layoutIfNeeded()

        let format = UIGraphicsImageRendererFormat()
        format.scale = 2
        let image = UIGraphicsImageRenderer(bounds: window.bounds, format: format).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        let data = try XCTUnwrap(image.pngData())
        try data.write(to: outputDir.appendingPathComponent("\(name).png"))
        let attachment = XCTAttachment(image: image)
        attachment.name = name
        attachment.lifetime = .keepAlways
        test.add(attachment)
        window.isHidden = true
    }
}

/// Forces the SwiftUI size-class environment values; nil leaves them alone.
struct SizeClassOverride: ViewModifier {
    let regular: Bool?

    @ViewBuilder
    func body(content: Content) -> some View {
        #if os(iOS)
        if let regular {
            content
                .environment(\.horizontalSizeClass, regular ? .regular : .compact)
                .environment(\.verticalSizeClass, .regular)
        } else {
            content
        }
        #else
        content
        #endif
    }
}

/// The iPhone app's screens expect the offline manager in the environment; tvOS has none.
struct OfflineEnvironment: ViewModifier {
    let app: AppModel
    func body(content: Content) -> some View {
        #if os(iOS)
        let offline = OfflineManager()
        offline.attach(app)
        return content.environment(offline)
        #else
        return content
        #endif
    }
}
