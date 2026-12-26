#if os(iOS)
import SwiftUI
import TachyonKit

/// One part of Home, with the server's real data, in a page long enough to scroll.
private struct HomePartTest: View {
    @Environment(AppModel.self) private var app
    let step: RotationStep
    @State private var home = Loadable<HomeData>()

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                Color.clear.frame(height: 80)
                if let data = home.value {
                    part(data)
                } else {
                    Text(home.error ?? "Loading Home...").padding()
                }
                Color.clear.frame(height: 700)
            }
        }
        .overlay(alignment: .top) {
            if step == .header { HomeHeader(scrolled: true) }
        }
        .background(Palette.bg.ignoresSafeArea())
        .task { await home.run(app: app) { try await $0.home() } }
    }

    @ViewBuilder
    private func part(_ data: HomeData) -> some View {
        let rows = data.rows.filter { !$0.items.isEmpty }
        switch step {
        case .top10, .top10Plain:
            if let top = (data.charts ?? []).first(where: { !$0.items.isEmpty }) {
                ChartRow(chart: top, seeAll: true)
                    .environment(\.plainRankNumerals, step == .top10Plain)
            } else {
                missing
            }
        case .continueRow:
            if let row = rows.first(where: { $0.id == "continue" }) { MediaRow(row: row) } else { missing }
        case .otherRows:
            ForEach(Array(rows.filter { $0.id != "continue" }.prefix(5))) { MediaRow(row: $0, about: data.about?[$0.id]) }
        case .moods:
            if data.moods == nil && data.band == nil { missing }
            if let moods = data.moods { MoodTilesView(moods: moods) }
            if let band = data.band { BandView(band: band) }
        case .header:
            ForEach(0..<30, id: \.self) { i in Text("Plain line \(i)").padding(.horizontal) }
        case .billboard:
            if let hero = data.hero { HeroView(hero: hero) } else { missing }
        }
    }

    private var missing: some View {
        Text("Your Home page doesn't have this part, so skip this test.").padding()
    }
}

/// Temporary: finds what restarts the iPhone on rotation. "Who's watching" is the one screen that
/// survives it, so from there the app's layers can be opened one at a time.
/// Round 2: the Home page restarted the phone once scrolled, so each of its parts on its own.
private enum RotationStep: String, CaseIterable, Identifiable {
    case top10 = "A. Top 10 row"
    case top10Plain = "B. Top 10, numbers without outline"
    case continueRow = "C. Continue watching"
    case otherRows = "D. Other poster rows"
    case moods = "E. Mood tiles and band"
    case header = "F. Frosted top bar"
    case billboard = "G. Big picture at the top"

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
                    Button("\(step.rawValue): scroll, rotate. Tap to go back") { self.step = nil }
                        .buttonStyle(.borderedProminent)
                        .padding(.top, 4)
                }
        } else {
            ProfilePickerView()
                .safeAreaInset(edge: .bottom) {
                    Button("Rotation test") { choosing = true }
                        .padding(12)
                }
                .confirmationDialog("Open one, scroll, rotate. Note every one that restarts the phone.", isPresented: $choosing, titleVisibility: .visible) {
                    ForEach(RotationStep.allCases) { s in
                        Button(s.rawValue) { step = s }
                    }
                }
        }
    }

    private func test(_ step: RotationStep) -> some View {
        NavigationStack {
            HomePartTest(step: step)
                .tachyonDestinations()
                .hideNavigationBar()
        }
    }
}
#endif
