import SwiftUI
import TachyonKit

/// Category pills for the Films, Shows and Search screens: genres, moods and where a title is
/// from, several at once (a title has to be in all of them). The ones picked come first.
struct CategoryPillsRow: View {
    @Environment(AppModel.self) private var app
    /// "movies", "shows" or "all": which titles the counts and the list are for.
    let kind: String
    @Binding var selected: [String]
    @State private var groups = Loadable<[CategoryGroup]>()

    private var pills: [CategoryRef] {
        CategoryPills.ordered(CategoryPills.pills(groups.value ?? []), selected: selected)
    }

    var body: some View {
        // The load hangs off a view that is always there. It used to hang off a Group that was empty until
        // the pills had loaded, and SwiftUI never starts a task attached to an empty view: the row stayed empty.
        VStack(spacing: 0) {
            Color.clear.frame(height: 0)
                .accessibilityHidden(true)
                .task(id: "\(kind)|\(app.refreshToken)") {
                    await groups.run(app: app) { try await $0.categories(kind: kind) }
                }
            if !pills.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Metrics.pick(8, tv: 12)) {
                        if !selected.isEmpty {
                            Button { selected = [] } label: { Chip(label: "Clear", selected: false) }
                                .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                                .accessibilityLabel("Clear categories")
                        }
                        ForEach(pills) { c in
                            let on = selected.contains(c.id)
                            Button { selected = CategoryPills.toggled(selected, c.id) } label: { Chip(label: c.name, selected: on) }
                                .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                                .accessibilityAddTraits(on ? [.isButton, .isSelected] : [.isButton])
                        }
                    }
                    .padding(.horizontal, Metrics.gutter)
                    .padding(.vertical, 6)
                }
                .scrollClipDisabled()
                .accessibilityLabel("Categories")
            }
        }
    }
}

/// Settings > Hide categories: titles in a picked category stay out of Home, Films, Shows and
/// Search for this profile.
struct HideCategoriesRows: View {
    @Environment(AppModel.self) private var app
    @State private var rows: [HideRow] = []
    @State private var loaded = false
    @State private var saving = false
    @State private var error: String?

    private var hidden: [String] { rows.filter(\.hidden).map(\.id) }
    private var groups: [(name: String, rows: [HideRow])] {
        var out: [(name: String, rows: [HideRow])] = []
        for r in rows {
            if let i = out.firstIndex(where: { $0.name == r.group }) { out[i].rows.append(r) } else { out.append((r.group, [r])) }
        }
        return out
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(12, tv: 20)) {
            Text("Anything in a category you pick here stays out of Home, Movies, Shows and Search for \(app.profile?.name ?? "this profile"). Other profiles aren't affected, and you can bring a category back any time.")
                .bodyText(Metrics.pick(13, tv: 22))
                .foregroundStyle(Palette.muted)
                .fixedSize(horizontal: false, vertical: true)
            ForEach(groups, id: \.name) { g in
                Text(g.name)
                    .bodyText(Metrics.pick(13, tv: 22), weight: 600)
                    .foregroundStyle(Palette.muted)
                    .accessibilityAddTraits(.isHeader)
                WrapLayout(spacing: Metrics.pick(8, tv: 12)) {
                    ForEach(g.rows) { r in
                        Button { save(CategoryPills.toggled(hidden, r.id)) } label: { Chip(label: r.name, selected: r.hidden) }
                            .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                            .disabled(saving)
                            .accessibilityLabel(r.hidden ? "\(r.name), hidden" : r.name)
                            .accessibilityAddTraits(r.hidden ? [.isButton, .isSelected] : [.isButton])
                    }
                }
            }
            if !hidden.isEmpty {
                Button("Show everything again") { save([]) }
                    .buttonStyle(SecondaryButtonStyle())
                    .disabled(saving)
            }
            if let error {
                Text(error).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.wait)
            } else if loaded && rows.isEmpty {
                Text("Couldn't load the categories.").bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.muted)
            }
        }
        .task {
            guard let client = app.client else { return }
            do { rows = try await client.hiddenCategories() } catch { self.error = error.localizedDescription }
            loaded = true
        }
    }

    private func save(_ ids: [String]) {
        error = nil
        saving = true
        Task {
            defer { saving = false }
            guard let client = app.client else { return }
            do {
                rows = try await client.setHiddenCategories(ids)
                // Home, the libraries, search and the sheet all read again
                app.refreshToken &+= 1
            } catch {
                self.error = error.localizedDescription
                app.handle(error)
            }
        }
    }
}
