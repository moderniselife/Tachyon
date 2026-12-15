import SwiftUI
import TachyonKit

/// Notes how long a recommendation card was on screen and how long it held focus (or the
/// pointer), and reports it when the card leaves (see `ImpressionLog`).
private struct ImpressionTracker: ViewModifier {
    let titleId: String
    let surface: String
    let slot: Int
    @FocusState private var focused: Bool
    @State private var visibleSince: Date?
    @State private var focusSince: Date?
    @State private var visibleMs = 0
    @State private var focusMs = 0

    func body(content: Content) -> some View {
        content
            .onAppear {
                visibleSince = Date()
                ImpressionLog.shared.onScreen(titleId: titleId, surface: surface, slot: slot)
            }
            .onDisappear { report() }
            #if os(tvOS)
            .focused($focused)
            .onChange(of: focused) { _, now in setFocus(now) }
            #else
            .onHover { setFocus($0) }
            #endif
    }

    private func setFocus(_ on: Bool) {
        if on, focusSince == nil { focusSince = Date() }
        if !on, let s = focusSince { focusMs += Int(Date().timeIntervalSince(s) * 1000); focusSince = nil }
    }

    private func report() {
        if let s = visibleSince { visibleMs += Int(Date().timeIntervalSince(s) * 1000); visibleSince = nil }
        setFocus(false)
        ImpressionLog.shared.record(titleId: titleId, surface: surface, slot: slot, visibleMs: visibleMs, focusMs: focusMs)
        visibleMs = 0
        focusMs = 0
    }
}

extension View {
    /// Track this card as shown in recommendation row `surface` at position `slot`.
    func impression(_ titleId: String, surface: String, slot: Int) -> some View {
        modifier(ImpressionTracker(titleId: titleId, surface: surface, slot: slot))
    }
}

/// Sends what the rows showed every 20 seconds while the app runs.
@MainActor enum ImpressionSender {
    private static var task: Task<Void, Never>?

    static func start(_ app: AppModel) {
        guard task == nil else { return }
        task = Task { @MainActor in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(20))
                guard let client = app.client, let body = ImpressionLog.shared.take() else { continue }
                try? await client.reportImpressions(body)
            }
        }
    }
}
