package dev.tachyon.android

import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import dev.tachyon.android.ui.FocusMemory
import dev.tachyon.android.ui.focusKey
import org.junit.Assert.*
import org.junit.Test

class FocusMemoryTest {
    private class Owner : LifecycleOwner {
        val registry = LifecycleRegistry.createUnsafe(this)
        override val lifecycle: Lifecycle get() = registry
    }

    private fun screen(): Pair<FocusMemory, Owner> {
        val owner = Owner().also { it.registry.currentState = Lifecycle.State.RESUMED }
        return FocusMemory().also { it.watch(owner.lifecycle) } to owner
    }

    @Test fun cardsOnTheSameTitleInTwoRowsAreTold() {
        assertNotEquals(focusKey("recent", "t1"), focusKey("top10", "t1"))
        assertEquals(focusKey(null, "t1"), focusKey(null, "t1"))
    }

    @Test fun nothingToRestoreOnFirstVisit() {
        val (m, _) = screen()
        m.last = "recent/t1"
        assertFalse(m.restoring)
        assertFalse(m.take("recent/t1"))
    }

    @Test fun focusGoesBackToTheCardThatWasOpened() {
        val (m, o) = screen()
        m.last = "recent/t9"
        o.registry.currentState = Lifecycle.State.CREATED   // another screen on top
        assertTrue(m.restoring)
        o.registry.currentState = Lifecycle.State.RESUMED   // back
        assertFalse("another card must not take it", m.take("recent/t1"))
        assertTrue(m.take("recent/t9"))
        assertFalse("only once", m.take("recent/t9"))
        assertFalse(m.restoring)
    }

    @Test fun watchingTheSameLifecycleTwiceDoesNotDoubleUp() {
        val (m, o) = screen()
        m.watch(o.lifecycle)
        m.last = "a/1"
        o.registry.currentState = Lifecycle.State.CREATED
        o.registry.currentState = Lifecycle.State.RESUMED
        assertTrue(m.take("a/1"))
    }
}
