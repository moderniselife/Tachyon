package dev.tachyon.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.GenreOption
import dev.tachyon.android.data.GenrePicks
import dev.tachyon.android.data.TasteUpdate
import dev.tachyon.android.data.TuneCard
import dev.tachyon.android.data.TuneLogic
import kotlinx.coroutines.launch

class TuneVm(private val app: AppContainer) : ViewModel() {
    var genres by mutableStateOf<List<GenreOption>>(emptyList())
        private set
    var picks by mutableStateOf<GenrePicks?>(null)
        private set
    var noKids by mutableStateOf<Boolean?>(null)
        private set
    var queue by mutableStateOf<List<TuneCard>>(emptyList())
        private set
    var loading by mutableStateOf(true)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    private val answered = HashSet<String>()

    init {
        viewModelScope.launch {
            runCatching {
                val mine = app.api.taste().genres
                // loved first, then avoided, then the rest
                genres = app.api.tasteGenres().sortedBy { if (it.id in mine.love) 0 else if (it.id in mine.avoid) 1 else 2 }
                picks = mine
                noKids = app.api.preferences().noKids
            }.onFailure { error = "Couldn't load your genres. Check the connection and try again." }
        }
        more()
    }

    fun more() {
        viewModelScope.launch {
            loading = queue.isEmpty()
            runCatching { app.api.tuneNext() }.fold(
                { queue = TuneLogic.merge(queue, it, answered) },
                { error = "Couldn't load titles. Check the connection and try again." },
            )
            loading = false
        }
    }

    fun cycle(id: String) {
        val before = picks ?: return
        val next = TuneLogic.cycle(before, id)
        picks = next
        error = null
        viewModelScope.launch {
            runCatching { app.api.saveTaste(TasteUpdate(genres = next)) }
                .onFailure { picks = before; error = "Couldn't save your genres. Try again." }
        }
    }

    fun hideKids(on: Boolean) {
        val before = noKids ?: return
        noKids = on
        viewModelScope.launch {
            runCatching { app.api.setPreferences(noKids = on) }
                .onFailure { noKids = before; error = "Couldn't save that setting. Try again." }
        }
    }

    /** The next card shows at once; the answer saves behind it. */
    fun answer(rating: String) {
        val card = queue.firstOrNull() ?: return
        answered += card.id
        queue = queue.drop(1)
        error = null
        viewModelScope.launch {
            runCatching { app.api.rateTitle(card.id, rating) }.fold(
                { if (queue.size <= TuneLogic.LOW) more() },
                {
                    answered -= card.id
                    queue = listOf(card) + queue
                    error = "Couldn't save that answer. Try again."
                },
            )
        }
    }
}

private val ANSWERS = listOf("love" to "Love it", "like" to "Like it", "dislike" to "Not for me", "unseen" to "Haven't seen it", "skip" to "Skip")

/** "Tune your recommendations" (the heart next to the profile picture). */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun TuneScreen(vm: TuneVm, onTrailer: (String) -> Unit, onBack: () -> Unit) {
    BackHandler(onBack = onBack)
    val tv = LocalIsTv.current
    val card = vm.queue.firstOrNull()
    val firstAnswer = remember { FocusRequester() }
    var focused by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(card != null) { if (tv && card != null && !focused) runCatching { firstAnswer.requestFocus(); focused = true } }
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = if (tv) 48.dp else 20.dp, vertical = 24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        TButton("Back", onBack)
        Text("Tune your recommendations", color = TColors.Text, fontSize = 26.sp, fontWeight = FontWeight.Bold)
        Text("Choose a genre to switch between love, avoid and neither.", color = TColors.Ink2)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            val picks = vm.picks
            if (picks != null) vm.genres.forEach { g ->
                val mark = if (g.id in picks.love) "♥ " else if (g.id in picks.avoid) "✕ " else ""
                Chip(mark + g.name, selected = mark.isNotEmpty()) { vm.cycle(g.id) }
            }
            vm.noKids?.let { on -> Chip("Hide kids' content: " + if (on) "On" else "Off", selected = on) { vm.hideKids(!on) } }
        }
        vm.error?.let { Text(it, color = TColors.Text) }
        if (card == null) {
            Text(if (vm.loading) "Finding titles…" else "That's all for now.", color = TColors.Ink2)
            if (!vm.loading && vm.error != null) TButton("Try again", vm::more)
        } else {
            var drag = 0f
            Column(
                Modifier.widthIn(max = 640.dp).fillMaxWidth().pointerInput(card.id) {
                    // swipe right: like it; left: not for me
                    detectHorizontalDragGestures(
                        onDragStart = { drag = 0f },
                        onDragEnd = { if (drag > 200f) vm.answer("like") else if (drag < -200f) vm.answer("dislike") },
                    ) { _, x -> drag += x }
                },
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                ArtBox(card.art, card.title, ArtKind.Backdrop, Modifier.fillMaxWidth().aspectRatio(16f / 9f))
                Text(card.title, color = TColors.Text, fontSize = 22.sp, fontWeight = FontWeight.SemiBold)
                Text(TuneLogic.meta(card), color = TColors.Ink2)
                card.overview?.let { Text(it, color = TColors.Ink2, maxLines = 5) }
                card.trailerKey?.let { key -> TButton("Watch trailer", { onTrailer(key) }) }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    ANSWERS.forEachIndexed { i, (rating, label) ->
                        TButton(label, { vm.answer(rating) }, if (i == 0) Modifier.focusRequester(firstAnswer) else Modifier, primary = i == 0)
                    }
                }
            }
        }
    }
}

/** The occasional card on Home asking for a few ratings; the server says when. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun TunePromptCard(app: AppContainer, profile: String, onRate: () -> Unit) {
    // asked once a session, so it stays put once shown
    var show by rememberSaveable(profile) { mutableStateOf(false) }
    var asked by rememberSaveable(profile) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(profile) {
        if (asked) return@LaunchedEffect
        // older servers have no prompt: nothing shows
        show = runCatching { app.api.tunePrompt() }.getOrDefault(false)
        asked = true
        if (show) runCatching { app.api.tunePromptAction("shown") }
    }
    if (!show) return
    Column(
        Modifier.fillMaxWidth().padding(horizontal = if (LocalIsTv.current) 48.dp else 20.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text("Help Tachyon pick better: rate a few titles", color = TColors.Text, fontWeight = FontWeight.SemiBold)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            TButton("Rate titles", { show = false; onRate() }, primary = true)
            TButton("Not now", { show = false })
            TButton("Don't ask again", { show = false; scope.launch { runCatching { app.api.tunePromptAction("never") } } })
        }
    }
}
