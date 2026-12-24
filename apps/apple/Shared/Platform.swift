import SwiftUI
import AVFoundation
import Observation
#if os(macOS)
import AppKit
import AVKit
#endif

// One codebase for iPhone/iPad, Apple TV and the Mac. The Mac is a native macOS app (AppKit
// underneath), not Mac Catalyst: the few UIKit pieces have AppKit stand-ins here, and the
// presentation modifiers the Mac lacks map to their nearest Mac form.

#if os(macOS)
typealias UIImage = NSImage
typealias UIFont = NSFont
typealias UIFontDescriptor = NSFontDescriptor

extension NSImage {
    /// UIKit's spelling, so image code is shared.
    var cgImage: CGImage? { cgImage(forProposedRect: nil, context: nil, hints: nil) }

    convenience init(cgImage: CGImage) {
        self.init(cgImage: cgImage, size: NSSize(width: cgImage.width, height: cgImage.height))
    }
}

extension Image {
    init(uiImage: NSImage) { self.init(nsImage: uiImage) }
}
#endif

/// Audio session setup: iOS and tvOS route and mix audio by session category; macOS has no sessions.
enum PlatformAudio {
    static func activate(movie: Bool) {
        #if os(watchOS)
        // The watch plays long-form audio to Bluetooth headphones: activating asks for a route
        // (the system shows its picker when none is connected).
        let s = AVAudioSession.sharedInstance()
        try? s.setCategory(.playback, mode: .default, policy: .longFormAudio)
        s.activate(options: []) { _, _ in }
        #elseif !os(macOS)
        let s = AVAudioSession.sharedInstance()
        try? s.setCategory(.playback, mode: movie ? .moviePlayback : .default)
        try? s.setActive(true)
        #endif
    }

    static func deactivate() {
        #if !os(macOS)
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        #endif
    }
}

extension View {
    /// A full-screen cover on iPhone, iPad and Apple TV; on the Mac a large sheet over the window.
    @ViewBuilder
    func coverScreen<Item: Identifiable, Content: View>(
        item: Binding<Item?>, onDismiss: (() -> Void)? = nil, @ViewBuilder content: @escaping (Item) -> Content
    ) -> some View {
        #if os(macOS)
        sheet(item: item, onDismiss: onDismiss) { content($0).macCoverSize() }
        #else
        fullScreenCover(item: item, onDismiss: onDismiss, content: content)
        #endif
    }

    @ViewBuilder
    func coverScreen<Content: View>(
        isPresented: Binding<Bool>, onDismiss: (() -> Void)? = nil, @ViewBuilder content: @escaping () -> Content
    ) -> some View {
        #if os(macOS)
        sheet(isPresented: isPresented, onDismiss: onDismiss) { content().macCoverSize() }
        #else
        fullScreenCover(isPresented: isPresented, onDismiss: onDismiss, content: content)
        #endif
    }

    /// Text fields for addresses, names and searches: no automatic capitals (iOS only).
    @ViewBuilder
    func noAutocapitalization() -> some View {
        #if os(macOS)
        self
        #else
        textInputAutocapitalization(.never)
        #endif
    }

    /// The navigation bar hidden (iOS, tvOS); the Mac has no navigation bar.
    @ViewBuilder
    func hideNavigationBar() -> some View {
        #if os(macOS)
        self
        #else
        toolbar(.hidden, for: .navigationBar)
        #endif
    }

    /// Players: no status bar or home indicator on iPhone.
    @ViewBuilder
    func hideSystemOverlays(_ hide: Bool = true) -> some View {
        #if os(iOS)
        statusBarHidden(hide).persistentSystemOverlays(hide ? .hidden : .automatic)
        #else
        self
        #endif
    }

    #if os(macOS)
    /// Covers open as sheets on the Mac: big enough for a player, and resizable with the window.
    fileprivate func macCoverSize() -> some View {
        frame(minWidth: 900, idealWidth: 1280, maxWidth: .infinity, minHeight: 560, idealHeight: 760, maxHeight: .infinity)
    }
    #endif
}

#if os(macOS)
/// AVPlayerView: the Mac's own player controls, full screen and Picture in Picture.
struct NativeVideo: NSViewRepresentable {
    let player: AVPlayer

    func makeNSView(context: Context) -> AVPlayerView {
        let v = AVPlayerView()
        v.player = player
        v.controlsStyle = .floating
        v.allowsPictureInPicturePlayback = true
        v.showsFullScreenToggleButton = true
        return v
    }

    func updateNSView(_ v: AVPlayerView, context: Context) {
        if v.player !== player { v.player = player }
    }
}
#endif

/// The video playing right now and how to control it, for screens other than the phone's own
/// player: the CarPlay video window draws the same player.
@MainActor
@Observable
final class NowWatching {
    static let shared = NowWatching()

    private(set) var player: AVPlayer?
    private(set) var title = ""
    @ObservationIgnored private(set) var close: (() -> Void)?

    func begin(_ player: AVPlayer, title: String, close: @escaping () -> Void) {
        self.player = player
        self.title = title
        self.close = close
    }

    func retitle(_ player: AVPlayer, _ title: String) {
        if self.player === player { self.title = title }
    }

    func end(_ player: AVPlayer) {
        guard self.player === player else { return }
        self.player = nil
        title = ""
        close = nil
    }
}
