import SwiftUI

@main
struct TachyonApp: App {
    @State private var model: AppModel

    init() {
        FontRegistrar.registerBundled()
        _model = State(initialValue: AppModel())
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
        }
    }
}
