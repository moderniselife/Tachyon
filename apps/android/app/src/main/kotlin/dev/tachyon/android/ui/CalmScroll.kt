package dev.tachyon.android.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.gestures.BringIntoViewSpec

/**
 * How far a list scrolls to show the focused item: not at all while it sits inside a comfortable
 * zone (a [margin] fraction in from each edge), else just enough to bring it back in. Compose's
 * TV default keeps the focused item on a pivot, and in a row inside a column the two lists kept
 * re-aiming at each other on every sideways press, bouncing the page up and down (motion sickness).
 * Here a sideways move inside an on-screen row can't move the page: its answer is 0.
 */
fun calmScrollDistance(offset: Float, size: Float, containerSize: Float, margin: Float = 0.12f): Float {
    val m = containerSize * margin
    val lead = offset - m
    val trail = offset + size - (containerSize - m)
    return when {
        size > containerSize - 2 * m -> if (offset < 0f || offset > containerSize - m) lead else 0f
        lead < 0f -> lead
        trail > 0f -> trail
        else -> 0f
    }
}

@OptIn(ExperimentalFoundationApi::class)
object CalmBringIntoView : BringIntoViewSpec {
    override fun calculateScrollDistance(offset: Float, size: Float, containerSize: Float): Float =
        calmScrollDistance(offset, size, containerSize)
}
