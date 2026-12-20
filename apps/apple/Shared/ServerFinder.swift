import SwiftUI
import TachyonKit
import Observation

/// What the first screen shows under "Servers on your network": it looks for a few seconds when the
/// screen opens (and again on request) and fills the list as servers answer.
@MainActor
@Observable
final class ServerFinder {
    var found: [FoundServer] = []
    var scanning = false
    private var task: Task<Void, Never>?

    func scan() {
        task?.cancel()
        found = []
        scanning = true
        task = Task {
            for await s in ServerDiscovery.find() where !Task.isCancelled {
                if !found.contains(where: { $0.id == s.id }) { found.append(s) }
            }
            if !Task.isCancelled { scanning = false }
        }
    }

    func stop() {
        task?.cancel()
        scanning = false
    }
}
