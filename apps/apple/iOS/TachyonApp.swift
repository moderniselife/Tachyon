import SwiftUI

@main
struct TachyonApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @State private var model: AppModel
    @State private var offline: OfflineManager

    init() {
        FontRegistrar.registerBundled()
        let m = AppModel()
        let o = OfflineManager()
        o.attach(m)
        _model = State(initialValue: m)
        _offline = State(initialValue: o)
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
                .environment(offline)
        }
    }
}
