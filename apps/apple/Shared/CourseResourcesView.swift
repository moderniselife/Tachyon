import SwiftUI
import TachyonKit
#if os(iOS)
import QuickLook
#endif
#if os(macOS)
import AppKit
#endif

/// The files next to a course, a section or a lesson. On iPhone, iPad and Mac each one can be
/// downloaded, opened and shared. Apple TV has no browser or Files app to open a PDF or a zip, so
/// it lists the names only and says where to open them.
struct ResourceList: View {
    let title: String
    let resources: [CourseResource]
    var indent: CGFloat = 0

    var body: some View {
        if !resources.isEmpty {
            VStack(alignment: .leading, spacing: Metrics.pick(2, tv: 8)) {
                Text(title)
                    .bodyText(Metrics.pick(12, tv: 18), weight: 600, style: .caption1)
                    .foregroundStyle(Palette.muted)
                    .accessibilityAddTraits(.isHeader)
                ForEach(resources) { r in ResourceRow(resource: r) }
            }
            .padding(.leading, indent)
            .padding(.vertical, Metrics.pick(4, tv: 8))
        }
    }
}

#if os(tvOS)
private struct ResourceRow: View {
    let resource: CourseResource

    var body: some View {
        HStack(spacing: 14) {
            Image(systemName: resource.symbol).foregroundStyle(Palette.muted).frame(width: 32)
            Text(resource.name).bodyText(22).foregroundStyle(Palette.soft).lineLimit(1)
            Spacer(minLength: 8)
            Text(resource.sizeLabel).bodyText(18).foregroundStyle(Palette.muted)
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
    }
}
#else
private struct OpenedFile: Identifiable {
    let id = UUID()
    let url: URL
}

private struct ResourceRow: View {
    @Environment(AppModel.self) private var app
    let resource: CourseResource
    @State private var file: URL?
    @State private var busy = false
    @State private var failed = false
    #if os(iOS)
    @State private var preview: OpenedFile?
    #endif

    var body: some View {
        HStack(spacing: 10) {
            Button { Task { await open() } } label: {
                HStack(spacing: 10) {
                    Image(systemName: resource.symbol).foregroundStyle(Palette.muted).frame(width: 22)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(resource.name).bodyText(14).foregroundStyle(Palette.text).lineLimit(1).truncationMode(.middle)
                        Text(failed ? "Couldn't download. Tap to try again." : resource.sizeLabel)
                            .bodyText(12, style: .caption1).foregroundStyle(Palette.muted)
                    }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(resource.name), \(resource.sizeLabel)")
            .accessibilityHint(file == nil ? "Downloads and opens the file" : "Opens the file")
            if busy {
                ProgressView().controlSize(.small)
            } else if let file {
                ShareLink(item: file) { Image(systemName: "square.and.arrow.up") }
                    .accessibilityLabel("Share \(resource.name)")
            } else {
                Button { Task { await fetchFile() } } label: { Image(systemName: "arrow.down.circle") }
                    .accessibilityLabel("Download \(resource.name)")
            }
        }
        .padding(.vertical, 6)
        #if os(iOS)
        .sheet(item: $preview) { QuickLookSheet(url: $0.url).ignoresSafeArea() }
        #endif
    }

    @discardableResult
    private func fetchFile() async -> URL? {
        if let file { return file }
        guard let client = app.client, !busy else { return nil }
        busy = true
        failed = false
        defer { busy = false }
        do {
            let url = try await client.downloadCourseResource(resource)
            file = url
            return url
        } catch {
            failed = true
            return nil
        }
    }

    private func open() async {
        guard let url = await fetchFile() else { return }
        #if os(iOS)
        preview = OpenedFile(url: url)
        #else
        NSWorkspace.shared.open(url)
        #endif
    }
}

#if os(iOS)
/// Quick Look: shows a PDF, image or document, with its own Share and Save to Files buttons.
private struct QuickLookSheet: UIViewControllerRepresentable {
    let url: URL

    func makeUIViewController(context: Context) -> QLPreviewController {
        let vc = QLPreviewController()
        vc.dataSource = context.coordinator
        return vc
    }

    func updateUIViewController(_ vc: QLPreviewController, context: Context) {}

    func makeCoordinator() -> Coordinator { Coordinator(url: url) }

    final class Coordinator: NSObject, QLPreviewControllerDataSource {
        let url: URL
        init(url: URL) { self.url = url }
        func numberOfPreviewItems(in controller: QLPreviewController) -> Int { 1 }
        func previewController(_ controller: QLPreviewController, previewItemAt index: Int) -> QLPreviewItem { url as NSURL }
    }
}
#endif
#endif
