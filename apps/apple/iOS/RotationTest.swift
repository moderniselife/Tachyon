#if os(iOS)
import SwiftUI

/// Temporary: finds what restarts the iPhone on rotation. "Who's watching" is the one screen that
/// survives it, so from there the app's layers can be opened one at a time.
private enum RotationStep: String, CaseIterable, Identifiable {
    case tabBar = "1. Tab bar only"
    case stacks = "2. Tab bar and page navigation"
    case backdrop = "3. Add the page background"
    case home = "4. Home page without the tab bar"

    var id: String { rawValue }
}

struct ProfilePickerWithRotationTest: View {
    @Environment(AppModel.self) private var app
    @State private var step: RotationStep?
    @State private var choosing = false

    var body: some View {
        if let step {
            test(step)
                .safeAreaInset(edge: .top) {
                    Button("\(step.rawValue): rotate now. Tap to go back") { self.step = nil }
                        .buttonStyle(.borderedProminent)
                        .padding(.top, 4)
                }
        } else {
            ProfilePickerView()
                .safeAreaInset(edge: .bottom) {
                    Button("Rotation test") { choosing = true }
                        .padding(12)
                }
                .confirmationDialog("Open one, rotate, and note the first that restarts the phone.", isPresented: $choosing, titleVisibility: .visible) {
                    ForEach(RotationStep.allCases) { s in
                        Button(s.rawValue) { step = s }
                    }
                }
        }
    }

    @ViewBuilder
    private func test(_ step: RotationStep) -> some View {
        switch step {
        case .tabBar:
            tabs { Color.black.ignoresSafeArea() }
        case .stacks:
            tabs {
                NavigationStack {
                    Color.black.ignoresSafeArea()
                        .hideNavigationBar()
                }
            }
        case .backdrop:
            tabs {
                NavigationStack {
                    ScrollView { Text("Empty page").padding(.top, 200).frame(maxWidth: .infinity) }
                        .ambientPage()
                        .miniPlayerInset()
                        .hideNavigationBar()
                }
            }
        case .home:
            NavigationStack {
                HomeView()
                    .tachyonDestinations()
                    .hideNavigationBar()
            }
        }
    }

    /// The same tab bar the app uses, around whatever `page` is.
    @ViewBuilder
    private func tabs<Page: View>(@ViewBuilder _ page: @escaping () -> Page) -> some View {
        if #available(iOS 18, *) {
            TabView {
                Tab("Home", systemImage: "house") { page() }
                Tab("My Stuff", systemImage: "person.crop.circle") { page() }
                Tab(role: .search) { page() }
            }
        } else {
            TabView {
                page().tabItem { Label("Home", systemImage: "house") }
                page().tabItem { Label("My Stuff", systemImage: "person.crop.circle") }
            }
        }
    }
}
#endif
