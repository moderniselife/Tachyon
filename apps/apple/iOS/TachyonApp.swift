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
        PlaybackDiagnostics.shared.start()
        let m = AppModel()
        AppModel.current = m
        #if os(iOS)
        WatchLink.shared.start()
        #endif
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
                // tachyon://party/CODE and tachyon://live/ID (the web app's "Open in app", shared links)
                .onOpenURL { model.open(url: $0) }
                // invite links opened as Universal Links (https://<landing host>/join#...)
                .onContinueUserActivity(NSUserActivityTypeBrowsingWeb) { if let url = $0.webpageURL { model.open(url: url) } }
                #if os(macOS)
                .frame(minWidth: 900, minHeight: 600)
                #else
                // The Apple Watch app signs in with whatever the phone is signed in as.
                .onChange(of: model.phase, initial: true) { _, phase in
                    WatchLink.shared.send(phase == .ready && !model.offlineOnly ? model.client : nil)
                }
                .onChange(of: model.profile?.id) { _, _ in
                    if model.phase == .ready { WatchLink.shared.send(model.client) }
                }
                #endif
        }
        #if os(macOS)
        .defaultSize(width: 1280, height: 820)
        #endif
    }
}
