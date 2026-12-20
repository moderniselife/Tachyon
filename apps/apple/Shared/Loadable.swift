import SwiftUI
import TachyonKit
import Observation

/// One async value with loading and error state.
@MainActor
@Observable
final class Loadable<T> {
    var value: T?
    var error: String?
    var isLoading = false

    func run(app: AppModel, _ op: (TachyonClient) async throws -> T) async {
        guard let client = app.client else { return }
        if value == nil { isLoading = true }
        error = nil
        do {
            let v = try await op(client)
            if Task.isCancelled { isLoading = false; return }
            value = v
        } catch {
            if Task.isCancelled {
                isLoading = false
                return
            }
            self.error = error.localizedDescription
            app.handle(error)
        }
        isLoading = false
    }
}

/// A page's first load, and a reload when what it shows changes (its filter, its search, a refresh
/// from somewhere else), but not when the page simply comes back into view after something was
/// pushed on top of it. A plain `.task(id:)` starts again on every return, which for a list that
/// resets itself meant Back threw away the pages loaded and the scroll position. A load that was
/// cut short (the page was covered while it ran) is run again on return.
private struct LoadTask<ID: Equatable>: ViewModifier {
    let id: ID
    let action: @MainActor () async -> Void
    @State private var loadedFor: ID?

    func body(content: Content) -> some View {
        content.task(id: id) {
            if loadedFor == id { return }
            await action()
            if !Task.isCancelled { loadedFor = id }
        }
    }
}

extension View {
    func loadTask<ID: Equatable>(id: ID, _ action: @escaping @MainActor () async -> Void) -> some View {
        modifier(LoadTask(id: id, action: action))
    }
}
