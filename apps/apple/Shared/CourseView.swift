import SwiftUI
import TachyonKit

/// A course's page: its cover, how far along you are, "Continue course", and its sections and lessons.
struct CourseView: View {
    @Environment(AppModel.self) private var app
    let id: String
    @State private var detail = Loadable<CourseDetail>()
    /// Sections shown open; the one holding the next lesson starts open.
    @State private var open: Set<String> = []
    @State private var openedFirst = false
    @State private var markError: String?

    var body: some View {
        ScrollView {
            if let d = detail.value {
                content(d)
            } else if let e = detail.error {
                ErrorBanner(message: e) { Task { await load() } }
            } else {
                Spinner()
            }
        }
        .ambientPage()
        .task(id: app.refreshToken) { await load() }
        .pushedScreen()
    }

    private func load() async {
        await detail.run(app: app) { try await $0.course(id: id) }
        guard !openedFirst, let d = detail.value else { return }
        openedFirst = true
        if let s = d.continueLesson?.sectionId ?? d.sections.first?.id { open.insert(s) }
    }

    @ViewBuilder
    private func content(_ d: CourseDetail) -> some View {
        let c = d.card
        VStack(alignment: .leading, spacing: Metrics.pick(16, tv: 28)) {
            HStack(alignment: .bottom, spacing: Metrics.pick(16, tv: 40)) {
                ArtView(art: c.art, title: c.title, shape: .poster, titleSize: 16, pixelWidth: 500)
                    .frame(width: Metrics.pick(120, pad: 170, tv: 280), height: Metrics.pick(180, pad: 255, tv: 420))
                    .clipShape(RoundedRectangle(cornerRadius: Metrics.cardRadius + 2))
                VStack(alignment: .leading, spacing: Metrics.pick(6, tv: 14)) {
                    Text(c.title)
                        .display(Metrics.pick(24, pad: 34, tv: 56), weight: 700, scaled: true)
                        .foregroundStyle(Palette.text)
                        .lineLimit(4)
                        .accessibilityAddTraits(.isHeader)
                    if let i = c.instructor { Text(i).bodyText(Metrics.pick(16, tv: 26), weight: 500).foregroundStyle(app.accentColor) }
                    Text([c.category, c.meta].compactMap { $0 }.joined(separator: " \u{00B7} "))
                        .bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.muted)
                    progressSummary(c)
                }
            }
            actions(d)
            if let text = d.description, !text.isEmpty {
                Text(text).bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.soft)
            }
            #if os(tvOS)
            if d.totalResources > 0 {
                Text("This course has files (\(d.totalResources)). Apple TV can't open them: use your iPhone, iPad or computer.")
                    .bodyText(22).foregroundStyle(Palette.muted)
            }
            #endif
            ResourceList(title: "Course files", resources: d.resources)
            ForEach(d.sections) { s in section(s, in: d) }
        }
        .padding(.horizontal, Metrics.gutter)
        .padding(.top, 8)
        .padding(.bottom, 40)
    }

    private func progressSummary(_ c: CourseCard) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            ProgressBar(value: Double(c.percent) / 100, height: Metrics.pick(5, tv: 8))
                .clipShape(Capsule())
                .frame(maxWidth: Metrics.pick(260, tv: 520))
            Text(c.completed ? "Completed" : "\(c.percent)% complete \u{00B7} \(c.completedLessons) of \(c.lessonCount) lessons")
                .bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.soft)
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private func actions(_ d: CourseDetail) -> some View {
        VStack(alignment: .leading, spacing: Metrics.pick(6, tv: 12)) {
            if let lesson = d.continueLessonId {
                HStack(spacing: Metrics.pick(12, tv: 20)) {
                    Button {
                        app.playLesson(lesson, course: d.card)
                    } label: {
                        Label(d.continueLabel, systemImage: d.card.completed ? "arrow.counterclockwise" : "play.fill")
                    }
                    .buttonStyle(PrimaryButtonStyle())
                    Menu {
                        Button { mark(done: true) } label: { Label("Mark course done", systemImage: "checkmark.circle") }
                        Button { mark(done: false) } label: { Label("Reset progress", systemImage: "arrow.counterclockwise") }
                    } label: {
                        Image(systemName: "ellipsis")
                    }
                    .buttonStyle(IconButtonStyle())
                    .accessibilityLabel("More")
                }
                if let next = d.continueLesson, !d.card.completed {
                    Text("Lesson \(next.index): \(next.title)")
                        .bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.muted)
                }
                if d.card.speed != 1 {
                    Text("Plays at \(PlayerSpeed.label(Float(d.card.speed))) in this course")
                        .bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.muted)
                }
            }
            if let e = markError { Text(e).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.muted) }
        }
    }

    /// Marks the course, a section or a lesson done (or forgets its progress), then reads the page again.
    private func mark(sectionId: String? = nil, lessonId: String? = nil, done: Bool) {
        Task {
            guard let client = app.client else { return }
            do {
                try await client.markCourse(id: id, sectionId: sectionId, lessonId: lessonId, done: done)
                markError = nil
                app.refreshToken += 1
            } catch {
                markError = "That didn't save. Try again."
                app.handle(error)
            }
        }
    }

    // MARK: Sections and lessons

    @ViewBuilder
    private func section(_ s: CourseSection, in d: CourseDetail) -> some View {
        let isOpen = open.contains(s.id)
        VStack(alignment: .leading, spacing: Metrics.pick(2, tv: 6)) {
            HStack(spacing: Metrics.pick(4, tv: 12)) {
            Button {
                if isOpen { open.remove(s.id) } else { open.insert(s.id) }
            } label: {
                HStack(spacing: Metrics.pick(10, tv: 16)) {
                    Image(systemName: s.completed ? "checkmark.circle.fill" : (isOpen ? "chevron.down" : "chevron.right"))
                        .foregroundStyle(s.completed ? app.accentColor : Palette.muted)
                        .frame(width: Metrics.pick(20, tv: 32))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(s.title).display(Metrics.pick(17, pad: 20, tv: 30), weight: 600, scaled: true)
                            .foregroundStyle(Palette.text).multilineTextAlignment(.leading).lineLimit(2)
                        Text("\(s.doneLabel) \u{00B7} \(s.percent)%")
                            .bodyText(Metrics.pick(12, tv: 18), style: .caption1).foregroundStyle(Palette.muted)
                    }
                    Spacer(minLength: 0)
                }
                .padding(.vertical, Metrics.pick(8, tv: 14))
                .padding(.horizontal, Metrics.pick(8, tv: 16))
                .contentShape(Rectangle())
            }
            .buttonStyle(FocusRingStyle(radius: 12))
            .accessibilityValue(isOpen ? "Expanded" : "Collapsed")
            Menu {
                if s.completed {
                    Button { mark(sectionId: s.id, done: false) } label: { Label("Mark section not done", systemImage: "arrow.counterclockwise") }
                } else {
                    Button { mark(sectionId: s.id, done: true) } label: { Label("Mark section done", systemImage: "checkmark.circle") }
                }
            } label: {
                Image(systemName: "ellipsis")
            }
            .buttonStyle(IconButtonStyle())
            .accessibilityLabel("More for \(s.title)")
            }
            if isOpen {
                ResourceList(title: "Section files", resources: s.resources, indent: Metrics.pick(28, tv: 48))
                ForEach(s.lessons) { l in
                    lessonRow(l, in: d)
                    ResourceList(title: "Lesson files", resources: l.resources, indent: Metrics.pick(52, tv: 90))
                }
            }
        }
    }

    private func lessonRow(_ l: CourseLesson, in d: CourseDetail) -> some View {
        Button {
            app.playLesson(l.id, course: d.card)
        } label: {
            HStack(spacing: Metrics.pick(12, tv: 20)) {
                Image(systemName: l.watched ? "checkmark.circle.fill" : "play.circle")
                    .foregroundStyle(l.watched ? app.accentColor : Palette.muted)
                    .frame(width: Metrics.pick(24, tv: 36))
                VStack(alignment: .leading, spacing: 3) {
                    Text("\(l.index). \(l.title)")
                        .bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.text)
                        .multilineTextAlignment(.leading).lineLimit(2)
                    if let p = l.progress, p > 0, !l.watched {
                        ProgressBar(value: p, height: 3).clipShape(Capsule()).frame(maxWidth: Metrics.pick(140, tv: 260))
                    }
                }
                Spacer(minLength: 8)
                if let ms = l.durationMs, ms > 0 {
                    Text(Format.duration(ms: ms)).bodyText(Metrics.pick(13, tv: 20), style: .footnote)
                        .foregroundStyle(Palette.muted).monospacedDigit()
                }
            }
            .padding(.vertical, Metrics.pick(8, tv: 14))
            .padding(.leading, Metrics.pick(28, tv: 48))
            .padding(.trailing, Metrics.pick(8, tv: 16))
            .contentShape(Rectangle())
        }
        .buttonStyle(FocusRingStyle(radius: 12))
        .contextMenu {
            if l.watched {
                Button { mark(lessonId: l.id, done: false) } label: { Label("Mark not done", systemImage: "arrow.counterclockwise") }
            } else {
                Button { mark(lessonId: l.id, done: true) } label: { Label("Mark done", systemImage: "checkmark.circle") }
            }
        }
        .accessibilityLabel("Lesson \(l.index), \(l.title)\(l.watched ? ", done" : "")")
    }
}
