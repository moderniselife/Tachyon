package dev.tachyon.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.DiscoverRow
import dev.tachyon.android.data.Load
import dev.tachyon.android.data.WhatPick
import dev.tachyon.android.data.WhatToWatchLogic
import dev.tachyon.android.data.WhatToWatchPage
import dev.tachyon.android.data.WtwChoices
import dev.tachyon.android.data.WtwOption
import dev.tachyon.android.data.loading
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** Steps 0 to 3 are the questions; [RESULTS] shows the pick. */
private const val RESULTS = 4

class WhatToWatchVm(private val app: AppContainer) : ViewModel() {
    var step by mutableIntStateOf(0)
        private set
    var choices by mutableStateOf(WtwChoices())
        private set
    /** The page with no answers: the shelves under the first question. */
    var intro by mutableStateOf<Load<WhatToWatchPage>>(Load.Loading)
        private set
    var page by mutableStateOf<Load<WhatToWatchPage>>(Load.Loading)
        private set
    var offset by mutableIntStateOf(0)
        private set
    private var skipped = false
    private var job: Job? = null

    init { loadIntro() }

    private fun loadIntro() {
        viewModelScope.launch { intro = loading { app.api.whatToWatch(WtwChoices()) } }
    }

    private fun fetch() {
        job?.cancel()
        page = Load.Loading
        offset = 0
        job = viewModelScope.launch { page = loading { app.api.whatToWatch(choices) } }
    }

    fun answer(value: String?) {
        when (step) {
            0 -> choices = choices.copy(kind = value)
            1 -> choices = choices.copy(mood = value)
            2 -> choices = choices.copy(time = value)
            3 -> choices = choices.copy(audience = value)
        }
        step += 1
        if (step == RESULTS) fetch()
    }

    /** "Surprise me": straight to a pick, no answers. */
    fun surprise() {
        choices = WtwChoices()
        skipped = true
        step = RESULTS
        fetch()
    }

    /** One step back; false when there is nowhere to go (the screen closes). */
    fun back(): Boolean {
        if (step == 0) return false
        job?.cancel()
        step = if (step == RESULTS && skipped) 0 else step - 1
        if (step < RESULTS) skipped = false
        return true
    }

    fun somethingElse() {
        val n = (page as? Load.Ok)?.value?.picks?.size ?: return
        offset = WhatToWatchLogic.nextOffset(offset, n)
    }

    fun moreLike(id: String) { choices = choices.copy(like = (choices.like + id).distinct()); fetch() }
    fun notThis(id: String) { choices = choices.copy(exclude = (choices.exclude + id).distinct()); fetch() }

    fun startOver() {
        job?.cancel()
        choices = WtwChoices()
        skipped = false
        step = 0
        offset = 0
        loadIntro()
    }

    fun retry() { if (step == RESULTS) fetch() else loadIntro() }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun WhatToWatchScreen(vm: WhatToWatchVm, onOpenTitle: (String) -> Unit, onClose: () -> Unit) {
    BackHandler { if (!vm.back()) onClose() }
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    val first = remember { FocusRequester() }
    val results = vm.step == RESULTS
    val ready = !results || vm.page is Load.Ok
    LaunchedEffect(vm.step, ready) { if (tv && ready) runCatching { first.requestFocus() } }
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(vertical = 24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Column(Modifier.padding(horizontal = pad), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            if (vm.step > 0) TButton("Back", { vm.back() }) else TButton("Back", onClose)
            when (vm.step) {
                0 -> Question("Film or show?", null, WhatToWatchLogic.kinds, first, vm::answer) {
                    TButton("Surprise me", vm::surprise, primary = true)
                }
                1 -> Question("What's the mood?", null, WhatToWatchLogic.moods, first, vm::answer)
                2 -> Question("How much time have you got?", null, WhatToWatchLogic.times(vm.choices.kind), first, vm::answer)
                3 -> Question("Who's watching?", null, WhatToWatchLogic.audiences, first, vm::answer)
                else -> Results(vm, first, onOpenTitle)
            }
        }
        // Under the first question: ones to pick up, rewatch or discover; under a result, the same.
        val shelves = if (results) (vm.page as? Load.Ok)?.value?.shelves else if (vm.step == 0) (vm.intro as? Load.Ok)?.value?.shelves else null
        shelves.orEmpty().forEach { Shelf(it, onOpenTitle) }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Question(
    title: String,
    caption: String?,
    options: List<WtwOption>,
    first: FocusRequester,
    onPick: (String?) -> Unit,
    extra: (@Composable () -> Unit)? = null,
) {
    Text(title, color = TColors.Text, fontSize = 26.sp, fontWeight = FontWeight.Bold)
    caption?.let { Text(it, color = TColors.Ink2) }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        options.forEachIndexed { i, o ->
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                TButton(o.label, { onPick(o.value) }, if (i == 0) Modifier.focusRequester(first) else Modifier)
                o.caption?.let { Text(it, color = TColors.Ink2, fontSize = 12.sp, modifier = Modifier.padding(start = 12.dp)) }
            }
        }
    }
    extra?.invoke()
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Results(vm: WhatToWatchVm, first: FocusRequester, onOpenTitle: (String) -> Unit) {
    val tv = LocalIsTv.current
    when (val p = vm.page) {
        is Load.Loading -> Text("Finding something for you…", color = TColors.Ink2)
        is Load.Err -> {
            Text("We couldn't load suggestions. Check your connection and try again.", color = TColors.Text)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TButton("Try again", vm::retry, Modifier.focusRequester(first), primary = true)
                TButton("Start over", vm::startOver)
            }
        }
        is Load.Ok -> {
            val picks = p.value.picks
            if (picks.isEmpty()) {
                Text("Nothing in your library fits that yet. Try changing an answer.", color = TColors.Text)
                TButton("Start over", vm::startOver, Modifier.focusRequester(first), primary = true)
                return
            }
            val big = picks[vm.offset.mod(picks.size)]
            WhatToWatchLogic.loosenedLine(p.value.loosened)?.let { Text(it, color = TColors.Ink2) }
            ArtBox(big.art, big.title, ArtKind.Backdrop, (if (tv) Modifier.width(480.dp) else Modifier.fillMaxWidth()).aspectRatio(16f / 9f), corner = 16.dp)
            Text(big.title, color = TColors.Text, fontSize = if (tv) 32.sp else 26.sp, fontWeight = FontWeight.Bold)
            val line = listOfNotNull(big.year?.toString(), big.detail).joinToString(" · ")
            if (line.isNotBlank()) Text(line, color = TColors.Ink2)
            if (big.reason.isNotBlank()) Text(big.reason, color = TColors.Text, fontWeight = FontWeight.Medium)
            big.overview?.let { Text(it, color = TColors.Ink2, maxLines = 3, overflow = TextOverflow.Ellipsis) }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                TButton("Something else", vm::somethingElse, Modifier.focusRequester(first), primary = true)
                TButton("Details", { onOpenTitle(big.id) })
                TButton("Start over", vm::startOver)
            }
            val more = WhatToWatchLogic.posters(picks, vm.offset)
            if (more.isNotEmpty()) {
                Text("Not quite right? Tell me more", color = TColors.Text, fontSize = 20.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(top = 8.dp))
                LazyRow(Modifier.holdSides(), horizontalArrangement = Arrangement.spacedBy(14.dp), contentPadding = PaddingValues(horizontal = 12.dp, vertical = if (tv) FocusRoom else 8.dp)) {
                    items(more, key = { it.id }) { m -> MorePoster(m, vm, onOpenTitle) }
                }
            }
        }
    }
}

@Composable
private fun MorePoster(m: WhatPick, vm: WhatToWatchVm, onOpenTitle: (String) -> Unit) {
    Column(Modifier.width(if (LocalIsTv.current) 150.dp else 140.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        PosterCard(m.card(), { onOpenTitle(m.id) }, surface = "wtw")
        TButton("More like this", { vm.moreLike(m.id) })
        TButton("Not this", { vm.notThis(m.id) })
    }
}

@Composable
private fun Shelf(row: DiscoverRow, onOpenTitle: (String) -> Unit) {
    if (row.items.isEmpty()) return
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    Section(row.title) {
        row.subtitle?.let { Text(it, color = TColors.Ink2, fontSize = if (tv) 15.sp else 12.5.sp, modifier = Modifier.padding(horizontal = pad)) }
        LazyRow(Modifier.holdSides(), contentPadding = PaddingValues(horizontal = pad, vertical = if (tv) FocusRoom else 8.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            items(row.items, key = { it.id }) { c ->
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    PosterCard(c, { onOpenTitle(c.id) }, surface = "wtw-${row.id}")
                    c.reason?.let { Text(it, color = TColors.Ink2, fontSize = 11.sp, maxLines = 2, modifier = Modifier.width(if (tv) 112.dp else 124.dp)) }
                }
            }
        }
    }
}
