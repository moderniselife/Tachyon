package dev.tachyon.android

import dev.tachyon.android.data.*
import org.junit.Assert.*
import org.junit.Test

class EpisodeNoteTest {
    @Test fun noteDecodesWhenPresent() {
        val c = TachyonJson.decodeFromString(TitleCard.serializer(), """{"id":"e7","kind":"episode","title":"Seven","note":"Now on season 2."}""")
        assertEquals("Now on season 2.", c.note)
    }

    @Test fun noteIsNullWhenAbsent() {
        val c = TachyonJson.decodeFromString(TitleCard.serializer(), """{"id":"e7","kind":"episode","title":"Seven"}""")
        assertNull(c.note)
    }
}
