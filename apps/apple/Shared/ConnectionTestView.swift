import SwiftUI
import TachyonKit
import Observation

/// Runs the connection test: this device to the server, then, for a title, the server to where
/// that title is stored. The server says which part is slow.
@MainActor
@Observable
final class ConnectionTester {
    enum State: Equatable {
        case idle
        case running(String)
        case done(ConnectionResult)
        case failed(String)
    }

    var state: State = .idle
    @ObservationIgnored private var task: Task<Void, Never>?

    var isRunning: Bool { if case .running = state { return true } else { return false } }

    /// Tests the link to `titleId`, or to the title played last when `useLastPlayed`.
    func start(client: TachyonClient?, titleId: String?, useLastPlayed: Bool) {
        guard !isRunning, let client else { return }
        state = .running("Starting\u{2026}")
        task = Task {
            do {
                let r = try await client.runConnectionTest(titleId: titleId, useLastPlayed: useLastPlayed) { line in
                    Task { @MainActor in if self.isRunning { self.state = .running(line) } }
                }
                if !Task.isCancelled { state = .done(r) }
            } catch is CancellationError {
                state = .idle
            } catch {
                if !Task.isCancelled { state = .failed(ConnectionLogic.errorText((error as? ApiError)?.message ?? (error as? LocalizedError)?.errorDescription)) }
            }
        }
    }

    func cancel() {
        task?.cancel()
        task = nil
        state = .idle
    }
}

/// The button, progress and result of a connection test; used in Settings, the title page's
/// "Test playback connection" sheet and the player.
struct ConnectionTestRows: View {
    @Environment(AppModel.self) private var app
    @State private var tester = ConnectionTester()
    var titleId: String?
    var useLastPlayed = false
    var startLabel = "Run connection test"
    var autoStart = false

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
            switch tester.state {
            case .idle:
                EmptyView()
            case .running(let line):
                Text(line).bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.muted)
            case .failed(let message):
                Text(message).bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.wait).fixedSize(horizontal: false, vertical: true)
            case .done(let r):
                Text(r.verdict.text)
                    .bodyText(Metrics.pick(16, tv: 26), weight: 600)
                    .foregroundStyle(Palette.text)
                    .fixedSize(horizontal: false, vertical: true)
                ForEach(Array(ConnectionLogic.lines(r).enumerated()), id: \.offset) { _, line in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(line.label).bodyText(Metrics.pick(12, tv: 20)).foregroundStyle(Palette.muted)
                        Text(line.value).bodyText(Metrics.pick(14, tv: 24)).foregroundStyle(Palette.text)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
            Button(buttonLabel) { tester.start(client: app.client, titleId: titleId, useLastPlayed: useLastPlayed) }
                .buttonStyle(PrimaryButtonStyle())
                .disabled(tester.isRunning)
        }
        .task { if autoStart, tester.state == .idle { tester.start(client: app.client, titleId: titleId, useLastPlayed: useLastPlayed) } }
        .onDisappear { tester.cancel() }
    }

    private var buttonLabel: String {
        switch tester.state {
        case .idle: return startLabel
        case .running: return "Testing\u{2026}"
        default: return "Test again"
        }
    }
}

/// "Test playback connection" for a title: opened from a title page or the player.
struct ConnectionTestSheet: View {
    let titleId: String
    var onClose: () -> Void

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 24)) {
                Text("Test playback connection")
                    .bodyText(Metrics.pick(20, tv: 34), weight: 600, style: .title3)
                    .foregroundStyle(Palette.text)
                    .accessibilityAddTraits(.isHeader)
                Text("Checks your connection to Tachyon and Tachyon\u{2019}s connection to where this is stored, and tells you which one is slow. It takes about 15 seconds and does not start playback.")
                    .bodyText(Metrics.pick(13, tv: 22))
                    .foregroundStyle(Palette.muted)
                    .fixedSize(horizontal: false, vertical: true)
                ConnectionTestRows(titleId: titleId, startLabel: "Start the test", autoStart: true)
                Button("Close", action: onClose).buttonStyle(SecondaryButtonStyle())
            }
            .padding(Metrics.pick(20, tv: 60))
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Color.black.opacity(0.001))
    }
}
