package dev.tachyon.android

import dev.tachyon.android.data.StartStage
import kotlinx.serialization.json.Json
import org.junit.Assert.*
import org.junit.Test

class StartStageTest {
    @Test fun saysTheStepAndTheLabel() {
        assertEquals("Step 2 of 3 \u00b7 Fetching the first part", StartStage(2, 3, "Fetching the first part").line())
    }
    @Test fun saysNothingWithoutUsableWords() {
        assertNull(StartStage().line())
        assertNull(StartStage(4, 3, "x").line())
        assertNull(StartStage(1, 3, " ").line())
    }
    @Test fun readsTheServersAnswer() {
        val s = Json { ignoreUnknownKeys = true }.decodeFromString(StartStage.serializer(), """{"stage":1,"steps":3,"label":"Contacting storage","ready":false,"more":1}""")
        assertEquals("Step 1 of 3 \u00b7 Contacting storage", s.line())
        assertFalse(s.ready)
    }
}
