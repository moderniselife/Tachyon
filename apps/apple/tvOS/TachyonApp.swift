import SwiftUI

@main
struct TachyonTVApp: App {
    @State private var model: AppModel

    init() {
        FontRegistrar.registerBundled()
        PlaybackDiagnostics.shared.start()
        _model = State(initialValue: AppModel())
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
                .onOpenURL { model.open(url: $0) }
        }
    }
}
