package dev.tachyon.android.ui

import androidx.compose.foundation.focusGroup
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewmodel.compose.LocalViewModelStoreOwner

/*
 * D-pad focus, shared by every list of cards.
 *
 * 1. The sides of a row or grid hold focus ([holdSides]). Without it, pressing Right on the last
 *    poster of a row (or Left on the first) finds nothing beside it and the search carries on
 *    through the whole screen, which ended on the profile icon in the top bar.
 * 2. Back puts focus back on the card that was opened ([rememberFocus]). Navigation drops the
 *    screen's composition while another screen is on top, so the focus is gone when it returns, and
 *    the system's first pick was whatever came first (the billboard, or a row title).
 */

/**
 * A focus group that keeps Left and Right inside it: at the first or last item, the key does
 * nothing. Up and Down leave it as usual. For rows, and grids (the last column's Right must not jump
 * to something above the grid).
 */
@OptIn(androidx.compose.ui.ExperimentalComposeUiApi::class)
fun Modifier.holdSides(): Modifier = this
    .focusProperties {
        exit = { d -> if (d == FocusDirection.Left || d == FocusDirection.Right) FocusRequester.Cancel else FocusRequester.Default }
    }
    .focusGroup()

/**
 * What one screen (one back stack entry) remembers about its focus. It lives in the entry's own
 * ViewModel store, so it outlives the screen's composition while something else is on top and goes
 * when the entry is popped.
 */
class FocusMemory : ViewModel() {
    /** Key of the card that last had focus on this screen. */
    var last: String? = null

    /** Key to give focus back to: set when the screen stops, taken by the card with that key. */
    var pending: String? by mutableStateOf(null)
        private set

    // A restore is only for the moments after coming back; this stops an old one firing later.
    private var deadline = Long.MAX_VALUE
    private var watching: Lifecycle? = null

    fun watch(lifecycle: Lifecycle) {
        if (watching === lifecycle) return
        watching = lifecycle
        lifecycle.addObserver(LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_STOP -> { pending = last; deadline = Long.MAX_VALUE }
                Lifecycle.Event.ON_RESUME -> if (pending != null) deadline = System.currentTimeMillis() + RESTORE_WINDOW_MS
                else -> {}
            }
        })
    }

    /** True once, for the card whose turn it is to take focus back. */
    fun take(key: String): Boolean {
        if (pending != key || System.currentTimeMillis() > deadline) return false
        pending = null
        return true
    }

    /** A screen coming back with a focus to restore: the billboard must not grab focus first. */
    val restoring: Boolean get() = pending != null && System.currentTimeMillis() <= deadline

    companion object { const val RESTORE_WINDOW_MS = 4000L }
}

@Composable
private fun rememberFocusMemory(): FocusMemory? {
    val owner = LocalViewModelStoreOwner.current ?: return null
    val memory = ViewModelProvider(owner)[FocusMemory::class.java]
    memory.watch(LocalLifecycleOwner.current.lifecycle)
    return memory
}

/** The screen's [FocusMemory.restoring], false where there is none (previews, tests). */
@Composable
fun isRestoringFocus(): Boolean = rememberFocusMemory()?.restoring == true

/**
 * Marks a card as one focus can come back to: [key] names it on its screen (its row and title, so
 * the same title in two rows is told apart). Put it right before the modifier that makes the card
 * focusable (`tvClickable`).
 */
@Composable
fun Modifier.rememberFocus(key: String?): Modifier {
    val tv = LocalIsTv.current
    val memory = rememberFocusMemory()
    val requester = remember { FocusRequester() }
    if (key == null || memory == null || !tv) return this
    LaunchedEffect(key) {
        if (memory.take(key)) {
            // The card is placed a frame or two after it is composed.
            repeat(5) {
                androidx.compose.runtime.withFrameNanos { }
                if (runCatching { requester.requestFocus() }.isSuccess) return@LaunchedEffect
            }
        }
    }
    return this.focusRequester(requester).onFocusChanged { if (it.isFocused) memory.last = key }
}
