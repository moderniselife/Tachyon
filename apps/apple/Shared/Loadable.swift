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
