package dev.tachyon.android.ui

import android.os.SystemClock
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import dev.tachyon.android.data.Impressions
import dev.tachyon.android.data.TitleCard

/** The title a card stands for in recommendations: an episode counts as its show. */
fun TitleCard.impressionId(): String = if (isEpisode) (showId ?: id) else id

private class Seen {
    var visibleSince = 0L
    var focusSince = 0L
    var visibleMs = 0L
    var focusMs = 0L
}

/**
 * Notes how long this card was at least half on screen and how long it held focus, and reports it
 * when the card leaves (see [Impressions]). Nothing without a surface (only recommendation rows).
 */
fun Modifier.impression(card: TitleCard, surface: String?, slot: Int): Modifier =
    if (surface == null) this else composed {
        val s = remember(card.id) { Seen() }
        DisposableEffect(card.id, surface) {
            onDispose {
                val now = SystemClock.elapsedRealtime()
                if (s.visibleSince > 0) s.visibleMs += now - s.visibleSince
                if (s.focusSince > 0) s.focusMs += now - s.focusSince
                Impressions.record(card.impressionId(), surface, slot, s.visibleMs, s.focusMs)
            }
        }
        this.onGloballyPositioned { c ->
            val area = c.size.width.toFloat() * c.size.height
            val b = c.boundsInWindow()
            val half = area > 0 && b.width * b.height >= area / 2
            val now = SystemClock.elapsedRealtime()
            if (half && s.visibleSince == 0L) s.visibleSince = now
            if (!half && s.visibleSince > 0) { s.visibleMs += now - s.visibleSince; s.visibleSince = 0 }
        }.onFocusChanged { f ->
            val now = SystemClock.elapsedRealtime()
            if (f.hasFocus && s.focusSince == 0L) s.focusSince = now
            if (!f.hasFocus && s.focusSince > 0) { s.focusMs += now - s.focusSince; s.focusSince = 0 }
        }
    }

/** The card was opened from a recommendation row. */
fun recordOpened(card: TitleCard, surface: String?, slot: Int) {
    if (surface != null) Impressions.record(card.impressionId(), surface, slot, opened = true)
}
