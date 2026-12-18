#if os(iOS)
import SwiftUI
import UIKit
import WebKit
import TachyonKit

// The built-in e-book reader (EPUB) for iPhone and iPad. The book is downloaded, its zip read in
// memory, and each chapter shown in a WKWebView that gets its files from the zip through a custom
// URL scheme: nothing is unpacked to disk and nothing is sent to a browser. Contents, text size,
// light or dark page, pages or scrolling, and resume where you stopped (saved to the server).

struct EpubTarget: Identifiable {
    let id: String
}

/// The page script: theme, text size, paging (columns) or scrolling, taps and swipes, and where the reader is.
private let readerScript = """
(function(){
  if (window.tach) return;
  var T = window.tach = {mode:'page', font:100, dark:true};
  function post(m){ try { window.webkit.messageHandlers.tach.postMessage(m); } catch(e) {} }
  T.apply = function(mode, font, dark){
    T.mode = mode; T.font = font; T.dark = dark;
    var m = document.querySelector('meta[name=viewport]');
    if (!m) { m = document.createElement('meta'); m.name = 'viewport'; document.head.appendChild(m); }
    m.content = 'width=device-width, initial-scale=1, minimum-scale=1, maximum-scale=1, user-scalable=no';
    var s = document.getElementById('tach-css');
    if (!s) { s = document.createElement('style'); s.id = 'tach-css'; document.head.appendChild(s); }
    var bg = dark ? '#14161d' : '#f5f1e8', fg = dark ? '#e8eaf0' : '#1a1a1a', ln = dark ? '#7c9cff' : '#2a56c6';
    var c = 'html{font-size:' + font + '% !important;-webkit-text-size-adjust:100% !important;background:' + bg + ' !important;}' +
      'body{background:' + bg + ' !important;color:' + fg + ' !important;margin:24px !important;line-height:1.55;overflow-wrap:break-word;}' +
      'body *{color:inherit !important;background-color:transparent !important;} body a,body a *{color:' + ln + ' !important;}' +
      'img,svg,video{max-width:100% !important;max-height:' + Math.round(window.innerHeight * 0.88) + 'px;height:auto !important;object-fit:contain;}';
    if (mode === 'page') {
      c += 'html{overflow:hidden !important;} body{height:' + (window.innerHeight - 48) + 'px !important;column-width:' + (window.innerWidth - 48) + 'px !important;column-gap:48px !important;column-fill:auto !important;}';
    } else {
      c += 'html{overflow-y:auto !important;overflow-x:hidden !important;}';
    }
    s.textContent = c;
  };
  T.pages = function(){ return Math.max(1, Math.ceil((document.documentElement.scrollWidth - 2) / window.innerWidth)); };
  T.page = function(){ return Math.round(window.scrollX / window.innerWidth); };
  T.max = function(){ return Math.max(0, document.documentElement.scrollHeight - window.innerHeight); };
  T.frac = function(){
    if (T.mode === 'page') { var n = T.pages(); return n <= 1 ? 0 : Math.min(1, T.page() / (n - 1)); }
    var m = T.max(); return m <= 0 ? 0 : Math.min(1, window.scrollY / m);
  };
  T.go = function(f){
    if (T.mode === 'page') { var n = T.pages(); window.scrollTo(Math.round(f * (n - 1)) * window.innerWidth, 0); }
    else window.scrollTo(0, f * T.max());
    return T.frac();
  };
  T.next = function(){
    if (T.mode === 'page') { var n = T.pages(), p = T.page(); if (p >= n - 1) return -1; window.scrollTo((p + 1) * window.innerWidth, 0); }
    else { if (window.scrollY >= T.max() - 2) return -1; window.scrollBy(0, Math.round(window.innerHeight * 0.9)); }
    return T.frac();
  };
  T.prev = function(){
    if (T.mode === 'page') { var p = T.page(); if (p <= 0) return -1; window.scrollTo((p - 1) * window.innerWidth, 0); }
    else { if (window.scrollY <= 2) return -1; window.scrollBy(0, -Math.round(window.innerHeight * 0.9)); }
    return T.frac();
  };
  T.anchor = function(id){
    var e = document.getElementById(id) || document.getElementsByName(id)[0];
    if (!e) return T.frac();
    if (T.mode === 'page') { var x = e.getBoundingClientRect().left + window.scrollX; window.scrollTo(Math.floor(x / window.innerWidth) * window.innerWidth, 0); }
    else e.scrollIntoView();
    return T.frac();
  };
  document.addEventListener('click', function(e){
    if (e.target.closest && e.target.closest('a')) return;
    if (T.mode !== 'page') { post('toggle'); return; }
    var w = window.innerWidth;
    post(e.clientX < w / 3 ? 'prev' : (e.clientX > w * 2 / 3 ? 'next' : 'toggle'));
  });
  var sx = 0, sy = 0;
  document.addEventListener('touchstart', function(e){ sx = e.touches[0].clientX; sy = e.touches[0].clientY; }, {passive:true});
  document.addEventListener('touchend', function(e){
    if (T.mode !== 'page') return;
    var dx = e.changedTouches[0].clientX - sx, dy = e.changedTouches[0].clientY - sy;
    if (Math.abs(dx) > 60 && Math.abs(dx) > Math.abs(dy) * 1.5) post(dx < 0 ? 'next' : 'prev');
  }, {passive:true});
})();
"""

private let epubScheme = "tachyon-epub"

/// Gives the web view the files of the book, straight from the zip.
private final class EpubSchemeHandler: NSObject, WKURLSchemeHandler {
    let archive: ZipArchive
    init(archive: ZipArchive) { self.archive = archive }

    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        guard let url = task.request.url else { task.didFailWithError(URLError(.badURL)); return }
        let path = String(url.path.drop(while: { $0 == "/" }))
        guard let data = archive.read(path) else {
            task.didReceive(HTTPURLResponse(url: url, statusCode: 404, httpVersion: nil, headerFields: nil)!)
            task.didFinish()
            return
        }
        let ext = (path as NSString).pathExtension.lowercased()
        let mime: String
        switch ext {
        case "xhtml", "html", "htm": mime = "text/html"
        case "css": mime = "text/css"
        case "svg": mime = "image/svg+xml"
        case "jpg", "jpeg": mime = "image/jpeg"
        case "png": mime = "image/png"
        case "gif": mime = "image/gif"
        case "webp": mime = "image/webp"
        case "otf": mime = "font/otf"
        case "ttf": mime = "font/ttf"
        case "woff": mime = "font/woff"
        case "woff2": mime = "font/woff2"
        default: mime = "application/octet-stream"
        }
        task.didReceive(URLResponse(url: url, mimeType: mime, expectedContentLength: data.count, textEncodingName: mime.hasPrefix("text/") ? "utf-8" : nil))
        task.didReceive(data)
        task.didFinish()
    }

    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}
}

/// Owns the web view: loads chapters, runs the page script, and reports taps and links.
@MainActor
private final class EpubWebController: NSObject, WKNavigationDelegate, WKScriptMessageHandler {
    let web: WKWebView
    var onFinished: (() -> Void)?
    var onLink: ((String, String?) -> Void)?
    var onTap: ((String) -> Void)?

    init(archive: ZipArchive) {
        let config = WKWebViewConfiguration()
        config.setURLSchemeHandler(EpubSchemeHandler(archive: archive), forURLScheme: epubScheme)
        config.defaultWebpagePreferences.allowsContentJavaScript = true
        web = WKWebView(frame: .zero, configuration: config)
        super.init()
        web.configuration.userContentController.add(self, name: "tach")
        web.navigationDelegate = self
        web.isOpaque = false
        web.backgroundColor = .clear
        web.scrollView.backgroundColor = .clear
        web.scrollView.contentInsetAdjustmentBehavior = .never
        web.scrollView.bounces = false
        web.scrollView.showsHorizontalScrollIndicator = false
    }

    func teardown() {
        web.configuration.userContentController.removeScriptMessageHandler(forName: "tach")
        web.navigationDelegate = nil
        web.stopLoading()
    }

    func open(_ path: String) {
        var c = URLComponents()
        c.scheme = epubScheme
        c.host = "book"
        c.path = "/" + path
        if let url = c.url { web.load(URLRequest(url: url)) }
    }

    /// Runs script and answers its number (the async `evaluateJavaScript` traps on scripts with no result).
    private func eval(_ js: String) async -> Any? {
        await withCheckedContinuation { cont in
            web.evaluateJavaScript(js) { result, _ in cont.resume(returning: result) }
        }
    }

    func run(_ js: String) async -> Double? {
        (await eval(js) as? NSNumber)?.doubleValue
    }

    func install(scroll: Bool, font: Int, dark: Bool) async {
        _ = await eval(readerScript)
        await apply(scroll: scroll, font: font, dark: dark)
    }

    func apply(scroll: Bool, font: Int, dark: Bool) async {
        _ = await eval("tach.apply('\(scroll ? "scroll" : "page")', \(font), \(dark));")
        web.scrollView.isScrollEnabled = scroll
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { onFinished?() }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard action.navigationType == .linkActivated, let url = action.request.url else { decisionHandler(.allow); return }
        decisionHandler(.cancel)
        if url.scheme == epubScheme {
            onLink?(String(url.path.drop(while: { $0 == "/" })), url.fragment)
        }
    }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        if let s = message.body as? String { onTap?(s) }
    }
}

private struct EpubWebView: UIViewRepresentable {
    let controller: EpubWebController
    func makeUIView(context: Context) -> WKWebView { controller.web }
    func updateUIView(_ view: WKWebView, context: Context) {}
}

struct EpubReaderView: View {
    @Environment(AppModel.self) private var app
    let bookId: String
    let onClose: () -> Void

    private enum Phase { case loading, ready, failed(String) }
    private static let fontSteps = [85, 100, 115, 130, 150, 175]

    @AppStorage("reader.font") private var font = 1
    @AppStorage("reader.dark") private var dark = true
    @AppStorage("reader.scroll") private var scroll = false

    @State private var phase: Phase = .loading
    @State private var book: EpubPackage?
    @State private var controller: EpubWebController?
    @State private var chapter = 0
    @State private var fraction = 0.0
    @State private var showBar = true
    @State private var showContents = false
    @State private var landFraction: Double?
    @State private var landAnchor: String?
    @State private var saveTask: Task<Void, Never>?
    @State private var title = ""

    private var bg: Color { dark ? Color(red: 0.078, green: 0.086, blue: 0.114) : Color(red: 0.961, green: 0.945, blue: 0.91) }
    private var fg: Color { dark ? Color(red: 0.91, green: 0.918, blue: 0.941) : Color(red: 0.1, green: 0.1, blue: 0.1) }
    private var progress: Double { EpubPosition.percent(chapter: chapter, fraction: fraction, chapters: book?.spine.count ?? 0) }
    private var fontIndex: Int { min(max(font, 0), Self.fontSteps.count - 1) }

    var body: some View {
        ZStack {
            bg.ignoresSafeArea()
            switch phase {
            case .loading:
                Spinner()
            case .failed(let message):
                VStack(spacing: 16) {
                    ErrorBanner(message: message) { Task { await load() } }
                    Button("Close") { onClose() }.buttonStyle(SecondaryButtonStyle())
                }
            case .ready:
                if let controller, let book {
                    VStack(spacing: 0) {
                        if showBar { toolbar(book) }
                        EpubWebView(controller: controller)
                            .ignoresSafeArea(edges: showBar ? .bottom : .all)
                        ZStack(alignment: .leading) {
                            Rectangle().fill(fg.opacity(0.15))
                            GeometryReader { g in Rectangle().fill(app.accentColor).frame(width: g.size.width * progress) }
                        }
                        .frame(height: 3)
                        .accessibilityElement()
                        .accessibilityLabel("Progress")
                        .accessibilityValue("\(Int(progress * 100)) percent")
                    }
                }
            }
        }
        .statusBarHidden(!showBar)
        .task { await load() }
        .onChange(of: font) { _, _ in relayout() }
        .onChange(of: dark) { _, _ in relayout() }
        .onChange(of: scroll) { _, _ in relayout() }
        .onDisappear {
            saveTask?.cancel()
            save(now: true)
            controller?.teardown()
        }
        .sheet(isPresented: $showContents) {
            if let book { contents(book) }
        }
    }

    private func toolbar(_ book: EpubPackage) -> some View {
        HStack(spacing: 4) {
            Button { onClose() } label: { Image(systemName: "chevron.down").frame(width: 40, height: 44) }
                .accessibilityLabel("Close book")
            Text(title.isEmpty ? (book.title ?? "") : title)
                .bodyText(15, weight: 600).foregroundStyle(fg).lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button { showContents = true } label: { Image(systemName: "list.bullet").frame(width: 40, height: 44) }
                .accessibilityLabel("Contents")
            Button { font = max(0, fontIndex - 1) } label: { Image(systemName: "textformat.size.smaller").frame(width: 40, height: 44) }
                .disabled(fontIndex == 0)
                .accessibilityLabel("Smaller text")
            Button { font = min(Self.fontSteps.count - 1, fontIndex + 1) } label: { Image(systemName: "textformat.size.larger").frame(width: 40, height: 44) }
                .disabled(fontIndex == Self.fontSteps.count - 1)
                .accessibilityLabel("Larger text")
            Button { dark.toggle() } label: { Image(systemName: dark ? "sun.max" : "moon").frame(width: 40, height: 44) }
                .accessibilityLabel(dark ? "Light page" : "Dark page")
            Button { scroll.toggle() } label: { Image(systemName: scroll ? "book.pages" : "arrow.up.and.down.text.horizontal").frame(width: 40, height: 44) }
                .accessibilityLabel(scroll ? "Turn pages" : "Scroll")
        }
        .font(.system(size: 17, weight: .medium))
        .foregroundStyle(fg)
        .padding(.horizontal, 8)
        .background(bg)
    }

    private func contents(_ book: EpubPackage) -> some View {
        NavigationStack {
            List(book.toc) { t in
                Button {
                    showContents = false
                    if let i = book.index(of: t.path) { open(i, fraction: t.fragment == nil ? 0 : nil, anchor: t.fragment) }
                } label: {
                    Text(t.label)
                        .foregroundStyle(book.spine.indices.contains(chapter) && book.spine[chapter] == t.path ? app.accentColor : Palette.text)
                        .padding(.leading, CGFloat(t.depth) * 16)
                }
            }
            .navigationTitle("Contents")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { showContents = false } } }
        }
    }

    // MARK: loading and moving

    private func load() async {
        phase = .loading
        guard let client = app.client else { phase = .failed("Not signed in."); return }
        do {
            let detail = try await client.book(id: bookId)
            let data = try await client.bookFile(id: bookId)
            let pkg = try EpubPackage(data: data)
            let resume = detail.resume.flatMap { r -> BookResume? in r.finished ? nil : r }
            let at = EpubPosition.decode(resume?.position, percent: resume?.percent ?? 0, chapters: pkg.spine.count)
            let c = EpubWebController(archive: pkg.archive)
            c.onFinished = { Task { await pageLoaded() } }
            c.onLink = { path, fragment in
                if let i = pkg.index(of: path) { open(i, fraction: fragment == nil ? 0 : nil, anchor: fragment) }
            }
            c.onTap = { tap in
                switch tap {
                case "next": Task { await turn(next: true) }
                case "prev": Task { await turn(next: false) }
                default: withAnimation { showBar.toggle() }
                }
            }
            title = detail.card.title
            book = pkg
            controller = c
            chapter = at.chapter
            fraction = at.fraction
            landFraction = at.fraction
            phase = .ready
            c.open(pkg.spine[at.chapter])
        } catch let e as ApiError {
            phase = .failed(e.message)
        } catch {
            phase = .failed("This book could not be opened.")
        }
    }

    /// A chapter has loaded: install the script, lay the page out and land where we should.
    private func pageLoaded() async {
        guard let controller else { return }
        await controller.install(scroll: scroll, font: Self.fontSteps[fontIndex], dark: dark)
        let anchor = landAnchor
        let frac = landFraction ?? 0
        landAnchor = nil
        landFraction = nil
        try? await Task.sleep(nanoseconds: 120_000_000)
        let js = anchor.map { "tach.anchor(\(jsString($0)))" } ?? "tach.go(\(frac))"
        if let f = await controller.run(js) { report(f) }
    }

    private func jsString(_ s: String) -> String {
        let data = (try? JSONSerialization.data(withJSONObject: [s])) ?? Data("[\"\"]".utf8)
        let arr = String(decoding: data, as: UTF8.self)
        return String(arr.dropFirst().dropLast())
    }

    private func open(_ index: Int, fraction frac: Double?, anchor: String? = nil) {
        guard let book, let controller else { return }
        let i = min(max(0, index), book.spine.count - 1)
        landFraction = frac
        landAnchor = anchor
        if i == chapter {
            Task {
                let js = anchor.map { "tach.anchor(\(jsString($0)))" } ?? "tach.go(\(frac ?? 0))"
                if let f = await controller.run(js) { report(f) }
            }
        } else {
            chapter = i
            controller.open(book.spine[i])
        }
    }

    private func turn(next: Bool) async {
        guard let book, let controller, let f = await controller.run(next ? "tach.next()" : "tach.prev()") else { return }
        if f < 0 {
            // past the edge of the chapter: the next one from its start, the previous from its end
            if next, chapter < book.spine.count - 1 { open(chapter + 1, fraction: 0) }
            else if !next, chapter > 0 { open(chapter - 1, fraction: 1) }
        } else {
            report(f)
        }
    }

    /// A change of text size, theme or layout: lay out again and stay at the same place.
    private func relayout() {
        guard let controller else { return }
        let f = fraction
        Task {
            await controller.apply(scroll: scroll, font: Self.fontSteps[fontIndex], dark: dark)
            try? await Task.sleep(nanoseconds: 80_000_000)
            if let now = await controller.run("tach.go(\(f))") { fraction = now }
        }
    }

    private func report(_ f: Double) {
        fraction = f
        saveTask?.cancel()
        saveTask = Task {
            try? await Task.sleep(nanoseconds: 1_500_000_000)
            if !Task.isCancelled { save(now: false) }
        }
    }

    private func save(now: Bool) {
        guard let client = app.client, let book else { return }
        let c = chapter, f = fraction, n = book.spine.count
        let pct = EpubPosition.percent(chapter: c, fraction: f, chapters: n)
        let done = c >= n - 1 && f >= 0.98
        let id = bookId
        Task { try? await client.saveReadProgress(id: id, position: EpubPosition.encode(chapter: c, fraction: f), percent: pct, finished: done) }
    }
}
#endif
