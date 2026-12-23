import SwiftUI
import TachyonKit

/// The Courses section: what you're part-way through, then every course with filters.
struct CoursesView: View {
    @Environment(AppModel.self) private var app
    @State private var status: CourseStatus = .all
    @State private var sort: CourseSort = .recent
    @State private var category: String?
    @State private var categories: [CourseCategory] = []
    @State private var pager = Pager<CourseCard>()
    @State private var continuing: [CourseCard] = []

    private var tile: CGFloat { Metrics.posterWidth }
    private var columns: [GridItem] {
        [GridItem(.adaptive(minimum: tile), spacing: Metrics.rowSpacing, alignment: .top)]
    }

    private var key: String { "\(status.rawValue)-\(sort.rawValue)-\(category ?? "")-\(app.refreshToken)" }

    private func fetch(_ client: TachyonClient, _ cursor: String?) async throws -> Page<CourseCard> {
        try await client.courses(category: category, status: status, sort: sort, cursor: cursor)
    }

    var body: some View {
        SectionScroll {
            VStack(alignment: .leading, spacing: Metrics.pick(14, tv: 28)) {
                ScreenTitle("Courses")
                ChipBar(options: CourseStatus.allCases.map { ($0, $0.label) }, selection: $status)
                if !categories.isEmpty { categoryRow }
                if !continuing.isEmpty, status == .all, category == nil { continueRow }
                if pager.items.isEmpty, pager.isLoading {
                    Spinner()
                } else if pager.items.isEmpty, let e = pager.error {
                    ErrorBanner(message: e) { Task { await reload() } }
                } else if pager.items.isEmpty {
                    ErrorBanner(message: status == .all && category == nil ? "No courses here yet." : "No courses match this filter.")
                } else {
                    LazyVGrid(columns: columns, alignment: .leading, spacing: Metrics.pick(16, tv: 40)) {
                        ForEach(pager.items) { c in
                            NavigationLink(value: Route.course(c.id)) { CourseTile(course: c, width: tile) }
                                .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                                .onAppear { pager.appeared(c, app: app, fetch: fetch) }
                        }
                    }
                    .padding(.horizontal, Metrics.gutter)
                    .padding(.vertical, 12)
                    if pager.isLoading { Spinner() }
                }
            }
            .padding(.bottom, 40)
        }
        .ambientPage()
        .loadTask(id: key) { await reload() }
        #if os(iOS)
        .refreshable { await reload() }
        #endif
    }

    private var categoryRow: some View {
        let options: [(String?, String)] = [(nil, "Any topic")] + categories.map { ($0.name, $0.name) }
        return ChipBar(options: options, selection: $category)
    }

    private var continueRow: some View {
        VStack(alignment: .leading, spacing: Metrics.pick(8, tv: 16)) {
            SectionTitle("Continue learning").padding(.horizontal, Metrics.gutter)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: Metrics.rowSpacing) {
                    ForEach(continuing) { c in
                        NavigationLink(value: Route.course(c.id)) { CourseTile(course: c, width: tile) }
                            .buttonStyle(FocusRingStyle(radius: Metrics.cardRadius))
                    }
                }
                .padding(.horizontal, Metrics.gutter)
                .padding(.vertical, 12)
            }
            .scrollClipDisabled()
        }
    }

    private func reload() async {
        pager.reset()
        await pager.loadMore(app: app, fetch: fetch)
        guard let client = app.client else { return }
        if let found = try? await client.courseCategories() { categories = found }
        if let page = try? await client.courses(status: .inprogress, sort: .lastPlayed, limit: 12) { continuing = page.items }
    }
}

/// A course's cover with its title, instructor and how far along you are.
struct CourseTile: View {
    let course: CourseCard
    let width: CGFloat

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ArtView(art: course.art, title: course.title, shape: .poster, titleSize: Metrics.pick(14, tv: 22), pixelWidth: 420)
                .frame(width: width, height: width * 1.5)
                .overlay(alignment: .topTrailing) {
                    if course.completed {
                        Image(systemName: "checkmark")
                            .font(.system(size: Metrics.pick(11, tv: 18), weight: .bold))
                            .foregroundStyle(.white)
                            .padding(5)
                            .background(Color.black.opacity(0.55), in: Circle())
                            .padding(6)
                    }
                }
                .overlay(alignment: .bottom) {
                    if let p = course.progress, !course.completed { ProgressBar(value: p) }
                }
                .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius))
            Text(course.title)
                .bodyText(Metrics.pick(13, tv: 20), weight: 600, style: .footnote)
                .foregroundStyle(Palette.text)
                .lineLimit(2)
                .frame(width: width, alignment: .leading)
            Text(subtitle)
                .bodyText(Metrics.pick(12, tv: 18), style: .caption1)
                .foregroundStyle(Palette.muted)
                .lineLimit(1)
                .frame(width: width, alignment: .leading)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([course.title, course.instructor, course.completed ? "Completed" : (course.percent > 0 ? "\(course.percent) percent done" : nil)].compactMap { $0 }.joined(separator: ", "))
    }

    private var subtitle: String {
        if course.completed { return "Completed" }
        if course.percent > 0 { return "\(course.percent)% done" }
        return course.instructor ?? course.category ?? course.meta
    }
}
