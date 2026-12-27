package dev.tachyon.android

import dev.tachyon.android.data.GenrePicks
import dev.tachyon.android.data.TuneCard
import dev.tachyon.android.data.TuneLogic
import org.junit.Assert.assertEquals
import org.junit.Test

class TuneLogicTest {
    @Test
    fun genresCycleLoveAvoidNeither() {
        val loved = TuneLogic.cycle(GenrePicks(), "family")
        assertEquals(GenrePicks(love = listOf("family")), loved)
        val avoided = TuneLogic.cycle(loved, "family")
        assertEquals(GenrePicks(avoid = listOf("family")), avoided)
        assertEquals(GenrePicks(), TuneLogic.cycle(avoided, "family"))
    }

    @Test
    fun answeredAndQueuedCardsDontComeBack() {
        fun card(id: String) = TuneCard(id = id, title = id)
        val queue = TuneLogic.merge(listOf(card("1")), listOf(card("1"), card("2"), card("3")), setOf("2"))
        assertEquals(listOf("1", "3"), queue.map { it.id })
    }
}
