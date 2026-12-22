import SwiftUI
import TachyonKit

/// Films, Shows and Search: a Categories button that opens the same sheet as Home's (the same categories, with the same
/// sub-categories to drill into), and what is picked as chips you can take off. Several: Match all (in every one, the default) or Match any.
struct CategoryPickerRow: View {
    @Environment(AppModel.self) private var app
    /// "movies", "shows" or "all": which titles the counts and the list are for.
    let kind: String
    @Binding var selected: [String]
    /// Several picked: a title in any of them (Match any) instead of all of them.
    @Binding var matchAny: Bool
    @State private var sheet = false
    @State private var names: [String: String] = [:]

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Metrics.pick(8, tv: 12)) {
                Button { sheet = true } label: {
                    GlassPill(label: selected.isEmpty ? "Categories" : "Categories (\(selected.count))", chevron: true)
                }
                .buttonStyle(FocusRingStyle(radius: 28))
                .accessibilityHint("Opens every category, to pick several")
                ForEach(selected, id: \.self) { id in
                    Button { selected.removeAll { $0 == id } } label: {
                        HStack(spacing: 6) {
                            Text(names[id] ?? id)
                            Image(systemName: "xmark").font(.system(size: Metrics.pick(10, tv: 16), weight: .bold))
                        }
                        .bodyText(Metrics.pick(14, tv: 22), weight: 550)
                        .foregroundStyle(Palette.bg)
                        .padding(.horizontal, Metrics.pick(13, tv: 22))
                        .frame(minHeight: Metrics.pick(34, tv: 56))
                        .background(Palette.ink, in: Capsule())
                    }
                    .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                    .accessibilityLabel("Remove \(names[id] ?? id)")
                }
                if selected.count > 1 {
                    Button { matchAny = false } label: { Chip(label: "Match all", selected: !matchAny) }
                        .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                        .accessibilityAddTraits(!matchAny ? [.isButton, .isSelected] : [.isButton])
                        .accessibilityHint("A title has to be in every picked category")
                    Button { matchAny = true } label: { Chip(label: "Match any", selected: matchAny) }
                        .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                        .accessibilityAddTraits(matchAny ? [.isButton, .isSelected] : [.isButton])
                        .accessibilityHint("A title can be in any one of the picked categories")
                    Button { selected = [] } label: { Chip(label: "Clear", selected: false) }
                        .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                        .accessibilityLabel("Clear categories")
                }
            }
            .padding(.horizontal, Metrics.gutter)
            .padding(.vertical, 6)
        }
        .scrollClipDisabled()
        .accessibilityLabel("Categories")
        .task(id: selected) {
            for id in selected where names[id] == nil {
                if let name = try? await app.client?.categoryName(id) { names[id] = name }
            }
        }
        .sheet(isPresented: $sheet) {
            CategorySheet(kind: kind, selected: $selected) { sheet = false }
                .environment(app)
                .preferredColorScheme(.dark)
                #if os(iOS)
                .presentationDetents([.large])
                .presentationDragIndicator(.visible)
                #endif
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
    @State private var open: String?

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
            Text("Anything in a category you pick here stays out of Home, Movies, Shows and Search for \(app.profile?.name ?? "this profile"). Tap \u{203A} to hide just part of one, like a single topic inside Thrillers. Other profiles aren't affected, and you can bring a category back any time.")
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
                        HStack(spacing: 2) {
                            Button { save(CategoryPills.toggled(hidden, r.id)) } label: { Chip(label: r.name, selected: r.hidden) }
                                .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                                .disabled(saving)
                                .accessibilityLabel(r.hidden ? "\(r.name), hidden" : r.name)
                                .accessibilityAddTraits(r.hidden ? [.isButton, .isSelected] : [.isButton])
                            if g.name != "Narrower" {
                                Button { open = open == r.id ? nil : r.id } label: {
                                    Chip(label: "\u{203A}", selected: open == r.id)
                                }
                                .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                                .accessibilityLabel("Sub-categories of \(r.name)")
                            }
                        }
                    }
                }
                if let root = g.rows.first(where: { $0.id == open }) {
                    HideDrill(root: root, busy: saving) { save(CategoryPills.toggled(hidden, $0)) }
                        .id("\(root.id)|\(rows.filter(\.hidden).count)")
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

/// Inside one hideable category, a level at a time: hide any sub-category, or go deeper.
private struct HideDrill: View {
    @Environment(AppModel.self) private var app
    let root: HideRow
    let busy: Bool
    let onToggle: (String) -> Void
    @State private var trail: [(id: String, name: String)] = []
    @State private var items: [TreeNode]?
    @State private var next: String?

    private var here: (id: String, name: String) { trail.last ?? (root.id, root.name) }

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 14)) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 4) {
                    Button(root.name) { trail = [] }.buttonStyle(FocusRingStyle(radius: 10))
                    ForEach(Array(trail.enumerated()), id: \.offset) { i, c in
                        Image(systemName: "chevron.right").font(.system(size: 11, weight: .semibold))
                        Button(c.name) { trail = Array(trail.prefix(i + 1)) }.buttonStyle(FocusRingStyle(radius: 10))
                    }
                }
                .bodyText(Metrics.pick(13, tv: 22), weight: 600)
                .foregroundStyle(Palette.ink)
            }
            if let items {
                if items.isEmpty {
                    Text("Nothing narrower than this.").bodyText(Metrics.pick(13, tv: 20)).foregroundStyle(Palette.muted)
                }
                WrapLayout(spacing: Metrics.pick(8, tv: 12)) {
                    ForEach(items) { n in
                        HStack(spacing: 2) {
                            Button { onToggle(n.id) } label: { Chip(label: n.name, selected: n.hidden || n.hiddenAbove) }
                                .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                                .disabled(busy || n.hiddenAbove)
                                .accessibilityLabel(n.hidden || n.hiddenAbove ? "\(n.name), hidden" : n.name)
                            if n.hasChildren {
                                Button { trail.append((n.id, n.name)) } label: { Chip(label: "\u{203A}", selected: false) }
                                    .buttonStyle(FocusRingStyle(radius: Metrics.pick(17, tv: 28)))
                                    .accessibilityLabel("Sub-categories of \(n.name)")
                            }
                        }
                    }
                }
                if next != nil {
                    Button("Show more") { Task { await more() } }.buttonStyle(SecondaryButtonStyle())
                }
            } else {
                Spinner()
            }
        }
        .padding(.leading, Metrics.pick(12, tv: 20))
        .task(id: here.id) {
            items = nil
            guard let l = try? await app.client?.categoryTree(parent: here.id) else { items = []; return }
            items = l.items
            next = l.nextCursor
        }
    }

    private func more() async {
        guard let cursor = next, let l = try? await app.client?.categoryTree(parent: here.id, cursor: cursor) else { return }
        items = (items ?? []) + l.items
        next = l.nextCursor
    }
}
