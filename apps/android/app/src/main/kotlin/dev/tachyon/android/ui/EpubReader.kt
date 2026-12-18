package dev.tachyon.android.ui

import android.annotation.SuppressLint
import android.content.Context
import android.webkit.MimeTypeMap
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.*
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.ByteArrayInputStream
import java.io.File

/** What the built-in reader needs to open a book: its details and the opened file. */
class EpubReaderVm(private val app: AppContainer, val id: String, private val cacheDir: File) : ViewModel() {
    var state by mutableStateOf<Load<Opened>>(Load.Loading); private set
    private var saveJob: Job? = null
    private var chapters = 0

    class Opened(val detail: BookDetail, val book: EpubBook, val start: EpubPosition.At)

    init { open() }

    fun open() {
        state = Load.Loading
        viewModelScope.launch {
            state = loading {
                val d = app.api.book(id)
                val url = d.fileUrl ?: error("This book has no file to read.")
                val file = File(cacheDir, "epub/$id.epub")
                app.api.downloadBookFile(url, file)
                val book = withContext(Dispatchers.IO) { runCatching { EpubBook.open(file) }.getOrElse { throw IllegalStateException("This book could not be opened.") } }
                chapters = book.spine.size
                val r = d.resume?.takeIf { !it.finished }
                Opened(d, book, EpubPosition.decode(r?.position, r?.percent ?: 0.0, chapters))
            }
        }
    }

    /** Saves where the reader is, a moment after the last page turn. */
    fun moved(chapter: Int, fraction: Double) {
        saveJob?.cancel()
        saveJob = app.scope.launch {
            delay(1500)
            val pct = EpubPosition.percent(chapter, fraction, chapters)
            val done = chapter >= chapters - 1 && fraction >= 0.98
            runCatching { app.api.saveReadProgress(id, EpubPosition.encode(chapter, fraction), pct, done) }
        }
    }

    override fun onCleared() {
        (state as? Load.Ok)?.value?.book?.close()
    }
}

/** The page script: theme, text size, paging (columns) or scrolling, and where the reader is. */
private const val READER_JS = """
(function(){
  var T = window.tach = {mode:'page', font:100, dark:true};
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
})();
"""

private const val HOST = "https://epub.tachyon.invalid/"

private class ReaderPrefs(ctx: Context) {
    private val p = ctx.getSharedPreferences("reader", Context.MODE_PRIVATE)
    var font: Int get() = p.getInt("font", 1); set(v) = p.edit().putInt("font", v).apply()
    var dark: Boolean get() = p.getBoolean("dark", true); set(v) = p.edit().putBoolean("dark", v).apply()
    var scroll: Boolean get() = p.getBoolean("scroll", false); set(v) = p.edit().putBoolean("scroll", v).apply()
}

private fun chapterUrl(book: EpubBook, chapter: Int) =
    HOST + book.spine[chapter].split('/').joinToString("/") { java.net.URLEncoder.encode(it, "UTF-8").replace("+", "%20") }

private val FONT_STEPS = listOf(85, 100, 115, 130, 150, 175)

/** The built-in e-book reader (EPUB): contents, text size, light or dark page, pages or scrolling, resumes where you stopped. */
@Composable
fun EpubReaderScreen(app: AppContainer, id: String, onClose: () -> Unit) {
    val ctx = LocalContext.current
    val vm: EpubReaderVm = viewModel(key = "epub-$id", factory = VmFactory { EpubReaderVm(app, id, File(ctx.cacheDir, "books")) })
    Box(Modifier.fillMaxSize().background(Color.Black)) {
        LoadView(vm.state, vm::open) { o -> ReaderBody(vm, o, onClose) }
    }
}

@SuppressLint("SetJavaScriptEnabled")
@Composable
private fun ReaderBody(vm: EpubReaderVm, o: EpubReaderVm.Opened, onClose: () -> Unit) {
    val ctx = LocalContext.current
    val tv = LocalIsTv.current
    val prefs = remember { ReaderPrefs(ctx) }
    val book = o.book
    var chapter by remember { mutableIntStateOf(o.start.chapter) }
    var font by remember { mutableIntStateOf(prefs.font.coerceIn(0, FONT_STEPS.lastIndex)) }
    var dark by remember { mutableStateOf(prefs.dark) }
    var scroll by remember { mutableStateOf(prefs.scroll) }
    var contents by remember { mutableStateOf(false) }
    var progress by remember { mutableFloatStateOf(EpubPosition.percent(o.start.chapter, o.start.fraction, book.spine.size).toFloat()) }
    var web by remember { mutableStateOf<WebView?>(null) }
    // where to land when the next chapter has loaded: a fraction, or an anchor in it
    var landFraction by remember { mutableStateOf<Double?>(o.start.fraction) }
    var landAnchor by remember { mutableStateOf<String?>(null) }
    var fraction by remember { mutableDoubleStateOf(o.start.fraction) }
    val keys = remember { FocusRequester() }

    val currentFont by rememberUpdatedState(font)
    val currentDark by rememberUpdatedState(dark)
    val currentScroll by rememberUpdatedState(scroll)
    val currentChapter by rememberUpdatedState(chapter)

    fun mode() = if (currentScroll) "scroll" else "page"
    fun apply(w: WebView) = w.evaluateJavascript("tach.apply('${mode()}', ${FONT_STEPS[currentFont]}, $currentDark);", null)
    fun report(f: Double) {
        fraction = f
        progress = EpubPosition.percent(currentChapter, f, book.spine.size).toFloat()
        vm.moved(currentChapter, f)
    }
    fun open(index: Int, frac: Double?, anchor: String? = null) {
        val i = index.coerceIn(0, book.spine.lastIndex)
        landFraction = frac; landAnchor = anchor
        if (i == chapter) {
            // already showing it: just move
            web?.let { w ->
                val js = if (anchor != null) "tach.anchor(${org.json.JSONObject.quote(anchor)})" else "tach.go(${frac ?: 0.0})"
                w.evaluateJavascript(js) { r -> r?.toDoubleOrNull()?.let(::report) }
            }
        } else chapter = i
    }
    fun turn(next: Boolean) {
        val w = web ?: return
        w.evaluateJavascript(if (next) "tach.next()" else "tach.prev()") { r ->
            val f = r?.toDoubleOrNull() ?: return@evaluateJavascript
            if (f < 0) {
                // past the edge of the chapter: the next one from its start, the previous from its end
                if (next && chapter < book.spine.lastIndex) open(chapter + 1, 0.0)
                else if (!next && chapter > 0) open(chapter - 1, 1.0)
            } else report(f)
        }
    }

    BackHandler { if (contents) contents = false else onClose() }
    LaunchedEffect(Unit) { if (tv) runCatching { keys.requestFocus() } }
    // a change of text size, theme or mode: re-lay out and stay at the same place
    LaunchedEffect(font, dark, scroll) {
        prefs.font = font; prefs.dark = dark; prefs.scroll = scroll
        web?.let { w -> apply(w); delay(80); w.evaluateJavascript("tach.go($fraction)") { r -> r?.toDoubleOrNull()?.let { fraction = it } } }
    }
    // the WebView loads the first chapter itself; later changes load here
    var loadedChapter by remember { mutableIntStateOf(chapter) }
    LaunchedEffect(chapter) {
        if (chapter != loadedChapter) {
            loadedChapter = chapter
            web?.loadUrl(chapterUrl(book, chapter))
        }
    }

    val bg = if (dark) Color(0xFF14161D) else Color(0xFFF5F1E8)
    val fg = if (dark) Color(0xFFE8EAF0) else Color(0xFF1A1A1A)

    if (contents) {
        TocList(book.toc, currentChapter = book.spine[chapter], onPick = { t ->
            contents = false
            val idx = book.indexOf(t.path)
            if (idx >= 0) open(idx, if (t.fragment == null) 0.0 else null, t.fragment)
        })
        return
    }

    Column(
        Modifier.fillMaxSize().background(bg),
    ) {
        Row(
            Modifier.fillMaxWidth().background(TColors.Ground).horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp, vertical = 6.dp).focusGroup(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TButton("Back", onClose)
            TButton("Contents", { contents = true })
            TButton("A−", { font = (font - 1).coerceAtLeast(0) }, enabled = font > 0)
            TButton("A+", { font = (font + 1).coerceAtMost(FONT_STEPS.lastIndex) }, enabled = font < FONT_STEPS.lastIndex)
            TButton(if (dark) "Light page" else "Dark page", { dark = !dark })
            TButton(if (scroll) "Pages" else "Scroll", { scroll = !scroll })
            Text("${(progress * 100).toInt()}%", Modifier.padding(horizontal = 8.dp), color = fg, fontSize = 13.sp, fontWeight = FontWeight.Medium)
        }
        // Left and right turn the page with a remote or keyboard; up goes to the buttons above
        Box(
            Modifier.weight(1f).fillMaxWidth()
                .focusRequester(keys).focusable()
                .onPreviewKeyEvent { e ->
                    if (e.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                    when (e.key) {
                        Key.DirectionRight, Key.PageDown, Key.Spacebar -> { turn(true); true }
                        Key.DirectionLeft, Key.PageUp -> { turn(false); true }
                        else -> false
                    }
                },
        ) {
            AndroidView(
                modifier = Modifier.fillMaxSize(),
                factory = { c ->
                    WebView(c).apply {
                        settings.javaScriptEnabled = true
                        settings.allowFileAccess = false
                        settings.allowContentAccess = false
                        settings.setSupportZoom(false)
                        settings.useWideViewPort = true
                        settings.loadWithOverviewMode = false
                        isFocusable = false
                        isFocusableInTouchMode = false
                        isHorizontalScrollBarEnabled = false
                        setBackgroundColor(android.graphics.Color.TRANSPARENT)
                        webViewClient = object : WebViewClient() {
                            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                                val u = request.url
                                if (!u.toString().startsWith(HOST)) return WebResourceResponse("text/plain", "utf-8", 403, "Blocked", emptyMap(), ByteArrayInputStream(ByteArray(0)))
                                val path = EpubBook.resolvePath("", u.encodedPath.orEmpty().let { java.net.URLDecoder.decode(it.replace("+", "%2B"), "UTF-8") })
                                val bytes = book.read(path) ?: return WebResourceResponse("text/plain", "utf-8", 404, "Not found", emptyMap(), ByteArrayInputStream(ByteArray(0)))
                                val ext = path.substringAfterLast('.', "").lowercase()
                                val mime = when (ext) {
                                    "xhtml", "html", "htm" -> "text/html"
                                    "css" -> "text/css"
                                    "svg" -> "image/svg+xml"
                                    "otf" -> "font/otf"
                                    "ttf" -> "font/ttf"
                                    "woff" -> "font/woff"
                                    "woff2" -> "font/woff2"
                                    else -> MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: "application/octet-stream"
                                }
                                return WebResourceResponse(mime, if (mime.startsWith("text/")) "utf-8" else null, ByteArrayInputStream(bytes))
                            }

                            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                                val s = request.url.toString()
                                if (s.startsWith(HOST)) {
                                    val path = EpubBook.resolvePath("", java.net.URLDecoder.decode(request.url.encodedPath.orEmpty().replace("+", "%2B"), "UTF-8"))
                                    val idx = book.indexOf(path)
                                    if (idx >= 0) open(idx, if (request.url.fragment == null) 0.0 else null, request.url.fragment)
                                }
                                return true
                            }

                            override fun onPageFinished(view: WebView, url: String?) {
                                view.evaluateJavascript(READER_JS, null)
                                apply(view)
                                val anchor = landAnchor
                                val frac = landFraction ?: 0.0
                                landAnchor = null; landFraction = null
                                view.postDelayed({
                                    val js = if (anchor != null) "tach.anchor(${org.json.JSONObject.quote(anchor)})" else "tach.go($frac)"
                                    view.evaluateJavascript(js) { r -> r?.toDoubleOrNull()?.let(::report) }
                                }, 120)
                            }
                        }
                        web = this
                        loadUrl(chapterUrl(book, chapter))
                    }
                },
                onRelease = { it.destroy(); web = null },
            )
            if (!scroll) {
                // touch: tap the left or right third, or swipe, to turn the page
                Box(
                    Modifier.fillMaxSize()
                        .pointerInput(Unit) {
                            detectTapGestures { p ->
                                if (p.x < size.width / 3f) turn(false) else if (p.x > size.width * 2f / 3f) turn(true)
                            }
                        }
                        .pointerInput(Unit) {
                            var dx = 0f
                            detectHorizontalDragGestures(
                                onDragStart = { dx = 0f },
                                onDragEnd = { if (dx < -60f) turn(true) else if (dx > 60f) turn(false) },
                            ) { _, d -> dx += d }
                        },
                )
            }
        }
        Box(Modifier.fillMaxWidth().height(3.dp).background(fg.copy(alpha = 0.15f))) {
            Box(Modifier.fillMaxHeight().fillMaxWidth(progress.coerceIn(0f, 1f)).background(LocalAccent.current))
        }
    }
}

@Composable
private fun TocList(toc: List<EpubTocItem>, currentChapter: String, onPick: (EpubTocItem) -> Unit) {
    val first = remember { FocusRequester() }
    val at = remember(toc, currentChapter) { toc.indexOfFirst { it.path == currentChapter }.coerceAtLeast(0) }
    LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
    Column(Modifier.fillMaxSize().background(TColors.Ground).padding(horizontal = screenPad(), vertical = 16.dp)) {
        ScreenTitle("Contents")
        Spacer(Modifier.height(8.dp))
        LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            itemsIndexed(toc) { i, t ->
                TButton(
                    t.label, { onPick(t) },
                    Modifier.fillMaxWidth().padding(start = (t.depth * 16).dp).then(if (i == at) Modifier.focusRequester(first) else Modifier),
                    selected = i == at,
                )
            }
        }
    }
}
