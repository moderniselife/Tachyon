package dev.tachyon.android.ui

import android.app.DownloadManager
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.widget.Toast
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** The Courses library: the profile's courses, with a row of what to carry on with and filters. */
class CoursesVm(private val app: AppContainer, private val libraryId: String) : ViewModel() {
    var status by mutableStateOf(""); private set
    var sort by mutableStateOf("recent"); private set
    var category by mutableStateOf<String?>(null); private set
    var categories by mutableStateOf<List<CourseCategory>>(emptyList()); private set
    var items by mutableStateOf<List<CourseCard>>(emptyList()); private set
    /** "Continue learning": courses part-way through, last played first. Only on the unfiltered view. */
    var continuing by mutableStateOf<List<CourseCard>>(emptyList()); private set
    var loading by mutableStateOf(false); private set
    var error by mutableStateOf<String?>(null); private set
    var name by mutableStateOf<String?>(null); private set

    private val pager = Pager { cursor -> app.api.courses(libraryId, status, sort, category, cursor) }
    private var job: Job? = null

    init {
        reload()
        viewModelScope.launch { runCatching { name = app.api.libraries().firstOrNull { it.id == libraryId }?.name } }
        viewModelScope.launch { runCatching { categories = app.api.courseCategories(libraryId) } }
        loadContinuing()
    }

    fun applyStatus(s: String) { if (s != status) { status = s; reload() } }
    fun applySort(s: String) { if (s != sort) { sort = s; reload() } }
    fun applyCategory(c: String?) { val next = if (c == category) null else c; if (next != category) { category = next; reload() } }

    val showContinuing: Boolean get() = status.isEmpty() && category == null && continuing.isNotEmpty()

    private fun loadContinuing() {
        viewModelScope.launch { runCatching { continuing = app.api.courses(libraryId, "inprogress", "lastPlayed", null, null, limit = 12).items } }
    }

    private fun reload() {
        job?.cancel()
        pager.reset(); items = emptyList(); error = null
        loadMore()
    }

    /** Coming back from a course: its percent moved. Replaces what is shown without clearing it, so focus stays put. */
    fun refresh() {
        loadContinuing()
        val keep = items.size.coerceIn(60, 200)
        viewModelScope.launch {
            runCatching { app.api.courses(libraryId, status, sort, category, null, keep) }.onSuccess { page ->
                if (items.isNotEmpty()) { items = page.items; pager.reset(); pager.seed(page.items, page.nextCursor) }
            }
        }
    }

    fun loadMore() {
        if (pager.loading || pager.done) return
        job = viewModelScope.launch {
            loading = true
            try { pager.loadMore(); items = pager.items; error = null }
            catch (e: CancellationException) { throw e }
            catch (e: Exception) { error = friendly(e) }
            finally { loading = false }
        }
    }
}

@Composable
fun CoursesScreen(vm: CoursesVm, libraries: List<Library>, libraryId: String, onSwitch: (String) -> Unit, onOpen: (CourseCard) -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    val state = rememberGridPaging(vm::loadMore, vm.items.size)
    androidx.lifecycle.compose.LifecycleEventEffect(androidx.lifecycle.Lifecycle.Event.ON_RESUME) { if (vm.items.isNotEmpty()) vm.refresh() }
    LazyVerticalGrid(
        state = state,
        columns = GridCells.Adaptive(if (tv) 240.dp else 160.dp),
        modifier = Modifier.fillMaxSize().holdSides(),
        contentPadding = PaddingValues(start = pad, end = pad, top = 12.dp, bottom = 32.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        item(span = { GridItemSpan(maxLineSpan) }) {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                val courseLibs = libraries.filter { it.kind == "courses" }
                if (courseLibs.size > 1) {
                    LazyRow(Modifier.holdSides(), horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(vertical = FocusRoom, horizontal = FocusRoom)) {
                        items(courseLibs, key = { it.id }) { l -> Chip(l.name, l.id == libraryId, TIcons.forLibraryKind(l.kind)) { onSwitch(l.id) } }
                    }
                } else ScreenTitle(vm.name ?: "Courses")
                LazyRow(Modifier.holdSides(), horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(vertical = FocusRoom, horizontal = FocusRoom)) {
                    items(CourseLogic.statuses, key = { it.first }) { (k, label) -> Chip(label, vm.status == k) { vm.applyStatus(k) } }
                }
                if (vm.categories.size > 1) LazyRow(Modifier.holdSides(), horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(vertical = FocusRoom, horizontal = FocusRoom)) {
                    items(vm.categories, key = { it.name }) { c -> Chip(c.name, vm.category.equals(c.name, true)) { vm.applyCategory(c.name) } }
                }
                LazyRow(Modifier.holdSides(), horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(vertical = FocusRoom, horizontal = FocusRoom), verticalAlignment = Alignment.CenterVertically) {
                    item { Text("Sort", color = TColors.Muted, fontSize = 13.sp, modifier = Modifier.padding(end = 4.dp)) }
                    items(CourseLogic.sorts, key = { it.first }) { (k, label) -> Chip(label, vm.sort == k) { vm.applySort(k) } }
                }
            }
        }
        if (vm.showContinuing) {
            item(span = { GridItemSpan(maxLineSpan) }) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Continue learning", fontWeight = FontWeight.SemiBold, fontSize = 18.sp)
                    LazyRow(Modifier.holdSides(), horizontalArrangement = Arrangement.spacedBy(14.dp), contentPadding = PaddingValues(vertical = FocusRoom, horizontal = FocusRoom)) {
                        items(vm.continuing, key = { it.id }) { c -> CourseTile(c, "continue", { onOpen(c) }, Modifier.width(if (tv) 240.dp else 200.dp)) }
                    }
                }
            }
        }
        items(vm.items, key = { it.id }) { c -> CourseTile(c, "all", { onOpen(c) }, Modifier.fillMaxWidth()) }
        pagedFooter(vm.loading, vm.error, vm.items.isEmpty(), emptyText(vm), vm::loadMore)
    }
}

private fun emptyText(vm: CoursesVm) = when {
    vm.status == "inprogress" -> "No course is in progress."
    vm.status == "completed" -> "You haven't finished a course yet."
    vm.status.isNotEmpty() || vm.category != null -> "No course matches this filter."
    else -> "No courses here yet."
}

/** A course: its cover with the progress along the bottom, the name, who teaches it and how far along you are. */
@Composable
private fun CourseTile(c: CourseCard, surface: String, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val tv = LocalIsTv.current
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        ArtBox(
            c.art, c.title, ArtKind.Poster,
            Modifier.fillMaxWidth().aspectRatio(16f / 9f).rememberFocus(focusKey(surface, c.id)).tvClickable(14f, tv, onClick),
            corner = 14.dp, titleSize = if (tv) 16 else 15,
        ) {
            if (c.percent > 0) ProgressBar(CourseLogic.fraction(c.percent), Modifier.align(Alignment.BottomCenter))
        }
        Text(c.title, fontSize = 13.sp, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
        CourseLogic.cardByline(c).takeIf { it.isNotEmpty() }?.let { Text(it, color = TColors.Muted, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
        Text(CourseLogic.cardProgress(c), color = TColors.Muted2, fontSize = 11.sp, maxLines = 1)
    }
}

/** One course: its progress, what to do next, the sections and lessons. Changes show at once; the page reads again quietly. */
class CourseVm(private val app: AppContainer, private val id: String) : ViewModel() {
    var state by mutableStateOf<Load<CourseDetail>>(Load.Loading); private set
    /** Something that did not work, in words ("Couldn't mark it done."); cleared by the next action. */
    var notice by mutableStateOf<String?>(null); private set

    init { refresh() }

    /** Reads the course again. A page that is showing stays on screen (and keeps its focus) while it does. */
    fun refresh() {
        viewModelScope.launch {
            val keep = state as? Load.Ok
            val r = loading { app.api.course(id) }
            state = if (r is Load.Err && keep != null) keep else r
        }
    }

    private fun act(failure: String, block: suspend () -> Unit) {
        viewModelScope.launch {
            notice = null
            runCatching { block() }.onFailure { if (it is CancellationException) throw it; notice = failure }
            refresh()
        }
    }

    fun toggleLesson(l: CourseLesson) = act("Couldn't change that lesson.") { app.api.setLessonDone(id, l.id, !l.watched) }
    fun toggleSection(s: CourseSection) = act("Couldn't change that section.") { app.api.setSectionDone(id, s.id, !s.completed) }
    fun toggleCourse(d: CourseDetail) = act("Couldn't change the course.") { app.api.setCourseDone(id, !d.completed) }
    fun setSpeed(speed: Float) = act("Couldn't save the speed.") { if (speed == 1f) app.api.clearCourseSpeed(id) else app.api.setCourseSpeed(id, speed) }
}

@Composable
@OptIn(ExperimentalLayoutApi::class)
fun CourseScreen(vm: CourseVm, onPlay: (lessonId: String) -> Unit) {
    val tv = LocalIsTv.current
    val pad = screenPad()
    androidx.lifecycle.compose.LifecycleEventEffect(androidx.lifecycle.Lifecycle.Event.ON_RESUME) { if (vm.state is Load.Ok) vm.refresh() }
    LoadView(vm.state, vm::refresh) { d ->
        val first = remember { FocusRequester() }
        val restoring = isRestoringFocus()
        LaunchedEffect(d.id) { if (tv && !restoring) runCatching { first.requestFocus() } }
        var open by rememberSaveable(d.id) { mutableStateOf<Set<String>?>(null) }
        // The section with the next lesson is open when the page opens; the others fold up so a long course is short to move through.
        val opened = open ?: setOfNotNull(CourseLogic.sectionToOpen(d))
        var speedDialog by remember { mutableStateOf(false) }
        val files = CourseLogic.canOpenFiles(tv)
        val context = LocalContext.current
        val media = LocalMedia.current
        val saveFile: (CourseResource) -> Unit = { r -> if (files) CourseFiles.download(context, media.base, media.token, r) }
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = pad, vertical = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            item(key = "head") { CourseHeader(d) }
            item(key = "buttons") {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    FlowRow(Modifier.holdSides(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        val lesson = CourseLogic.continueLessonId(d)
                        if (lesson != null) TButton(CourseLogic.continueLabel(d), { onPlay(lesson) }, Modifier.focusRequester(first), primary = true)
                        TButton(if (d.completed) "Mark not done" else "Mark course done", { vm.toggleCourse(d) }, if (lesson == null) Modifier.focusRequester(first) else Modifier)
                        TButton("Speed " + CourseLogic.speedLabel(CourseLogic.speedOf(d.speed)), { speedDialog = true })
                    }
                    CourseLogic.continueDetail(d)?.let { Text(it, color = TColors.Muted, fontSize = 13.sp) }
                    vm.notice?.let { Text(it, color = TColors.Ink2, fontSize = 13.sp) }
                }
            }
            if (!d.description.isNullOrBlank()) item(key = "about") { Text(d.description, color = TColors.Muted2, fontSize = 14.sp) }
            if (d.resources.isNotEmpty()) item(key = "files") { ResourceList("Course files", d.resources, files, saveFile) }
            d.sections.forEach { s ->
                val isOpen = s.id in opened
                item(key = "s-${s.id}") {
                    SectionRow(s, isOpen, onToggleOpen = { open = if (isOpen) opened - s.id else opened + s.id }, onToggleDone = { vm.toggleSection(s) })
                }
                if (isOpen) {
                    if (s.resources.isNotEmpty()) item(key = "sf-${s.id}") { Box(Modifier.padding(start = 12.dp)) { ResourceList("Section files", s.resources, files, saveFile, small = true) } }
                    items(s.lessons, key = { "l-${it.id}" }) { l -> LessonRow(l, { onPlay(l.id) }, { vm.toggleLesson(l) }, files, saveFile) }
                }
            }
            if (!files && (d.resources.isNotEmpty() || d.sections.any { s -> s.resources.isNotEmpty() || s.lessons.any { it.resources.isNotEmpty() } })) {
                item(key = "tvnote") { Text("Files are listed by name here. To open one, use the Tachyon app on a phone or tablet, or the web app.", color = TColors.Muted, fontSize = 13.sp, modifier = Modifier.padding(top = 8.dp)) }
            }
        }
        if (speedDialog) SpeedDialog(CourseLogic.speedOf(d.speed), onPick = { speedDialog = false; vm.setSpeed(it) }, onDismiss = { speedDialog = false })
    }
}

@Composable
private fun CourseHeader(d: CourseDetail) {
    val tv = LocalIsTv.current
    Row(horizontalArrangement = Arrangement.spacedBy(18.dp)) {
        ArtBox(d.art, d.title, ArtKind.Poster, Modifier.width(if (tv) 240.dp else 150.dp).aspectRatio(16f / 9f), corner = 12.dp, titleSize = 13)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            ScreenTitle(d.title)
            CourseLogic.cardByline(CourseCard(d.id, title = d.title, instructor = d.instructor, category = d.category)).takeIf { it.isNotEmpty() }?.let { Text(it, color = LocalAccent.current, fontSize = 15.sp) }
            Text(CourseLogic.summary(d.sectionCount, d.lessonCount, d.durationMs), color = TColors.Muted, fontSize = 13.sp)
            ProgressBar(CourseLogic.fraction(d.percent), Modifier.widthIn(max = 360.dp), height = 5.dp)
            Text(CourseLogic.percentLabel(d.percent, d.completed) + if (d.lessonCount > 0) " · " + CourseLogic.lessonsDone(d.completedLessons, d.lessonCount) else "", color = TColors.Muted2, fontSize = 13.sp)
        }
    }
}

/** A section: tap the title to fold it open or shut; the pill beside it marks the whole section done. */
@Composable
private fun SectionRow(s: CourseSection, open: Boolean, onToggleOpen: () -> Unit, onToggleDone: () -> Unit) {
    val tv = LocalIsTv.current
    Row(Modifier.fillMaxWidth().padding(top = 10.dp).holdSides(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f).rememberFocus(focusKey("section", s.id)).tvClickable(12f, tv, 1.01f, onToggleOpen).padding(horizontal = 8.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text((if (open) "▾  " else "▸  ") + s.title, fontWeight = FontWeight.SemiBold, fontSize = 17.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(CourseLogic.lessonsDone(s.completedLessons, s.lessonCount) + " · " + CourseLogic.percentLabel(s.percent, s.completed), color = TColors.Muted, fontSize = 12.sp)
            ProgressBar(CourseLogic.fraction(s.percent), Modifier.widthIn(max = 300.dp), height = 3.dp)
        }
        SmallPill(if (s.completed) "Mark not done" else "Mark done", s.completed, onToggleDone)
    }
}

@Composable
private fun LessonRow(l: CourseLesson, onPlay: () -> Unit, onToggleDone: () -> Unit, files: Boolean, onFile: (CourseResource) -> Unit) {
    val tv = LocalIsTv.current
    Column(Modifier.fillMaxWidth().padding(start = 12.dp)) {
        Row(Modifier.fillMaxWidth().holdSides(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier.weight(1f).rememberFocus(focusKey("lesson", l.id)).tvClickable(10f, tv, 1.01f, onPlay).padding(horizontal = 8.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(if (l.watched) "✓" else l.index.takeIf { it > 0 }?.toString() ?: l.number.toString(), color = if (l.watched) LocalAccent.current else TColors.Muted, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.widthIn(min = 28.dp))
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Text(l.title, fontSize = 15.sp, maxLines = 2, overflow = TextOverflow.Ellipsis, color = if (l.watched) TColors.Muted2 else TColors.Text)
                    val sub = listOfNotNull(CourseLogic.lessonLength(l), if (CourseLogic.lessonBar(l) != null) "In progress" else null).joinToString(" · ")
                    if (sub.isNotEmpty()) Text(sub, color = TColors.Muted, fontSize = 12.sp)
                    CourseLogic.lessonBar(l)?.let { ProgressBar(it, Modifier.widthIn(max = 240.dp)) }
                }
            }
            SmallPill(if (l.watched) "Not done" else "Mark done", l.watched, onToggleDone)
        }
        if (l.resources.isNotEmpty()) Column(Modifier.padding(start = 48.dp, bottom = 4.dp)) {
            l.resources.forEach { r -> ResourceLine(r, files, onFile) }
        }
    }
}

/** A list of files. On a phone each one downloads; on a TV there is nothing to open them with, so only the names show. */
@Composable
private fun ResourceList(title: String, resources: List<CourseResource>, files: Boolean, onFile: (CourseResource) -> Unit, small: Boolean = false) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(title, fontWeight = FontWeight.SemiBold, fontSize = if (small) 14.sp else 16.sp)
        resources.forEach { r -> ResourceLine(r, files, onFile) }
    }
}

@Composable
private fun ResourceLine(r: CourseResource, files: Boolean, onFile: (CourseResource) -> Unit) {
    val tv = LocalIsTv.current
    val label = CourseLogic.resourceLine(r)
    if (files) Text(label + "  ↓", color = LocalAccent.current, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.tvClickable(8f, tv) { onFile(r) }.padding(vertical = 6.dp, horizontal = 4.dp))
    else Text(label, color = TColors.Muted2, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(vertical = 2.dp))
}

@Composable
@OptIn(ExperimentalLayoutApi::class)
private fun SpeedDialog(current: Float, onPick: (Float) -> Unit, onDismiss: () -> Unit) {
    val focus = remember { FocusRequester() }
    TDialog("Playback speed for this course", onDismiss) {
        LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
        FlowRow(Modifier.focusGroup().padding(FocusRoom), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            CourseLogic.speeds.forEach { s -> Box(if (s == current) Modifier.focusRequester(focus) else Modifier) { Chip(CourseLogic.speedLabel(s), s == current) { onPick(s) } } }
        }
    }
}

/** Saving a lesson's file on a phone or tablet: the system's download manager, shown in Downloads. */
object CourseFiles {
    fun download(context: Context, base: String, token: String?, r: CourseResource) {
        val name = CourseLogic.safeFileName(r.name)
        val ok = runCatching {
            val req = DownloadManager.Request(Uri.parse(CourseLogic.resourceUrl(base, r)))
                .setTitle(name)
                .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
            token?.let { req.addRequestHeader("Authorization", "Bearer $it") }
            r.mime.takeIf { it.isNotBlank() }?.let { req.setMimeType(it) }
            // Android 10 and later let the download manager write to Downloads without asking; older ones keep it in the app's own folder.
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) req.setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, name)
            else req.setDestinationInExternalFilesDir(context, Environment.DIRECTORY_DOWNLOADS, name)
            (context.getSystemService(Context.DOWNLOAD_SERVICE) as DownloadManager).enqueue(req)
        }.isSuccess
        Toast.makeText(context, if (ok) "Downloading $name. It will be in your Downloads." else "Couldn't download $name.", Toast.LENGTH_LONG).show()
    }
}
