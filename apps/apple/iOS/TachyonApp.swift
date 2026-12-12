import SwiftUI

@main
struct TachyonApp: App {
    #if os(iOS)
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    #endif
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
                #if os(macOS)
                .frame(minWidth: 900, minHeight: 600)
                #endif
        }
        #if os(macOS)
        .defaultSize(width: 1280, height: 820)
        #endif
    }
}
