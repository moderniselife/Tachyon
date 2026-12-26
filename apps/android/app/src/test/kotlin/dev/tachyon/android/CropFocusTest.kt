package dev.tachyon.android

import dev.tachyon.android.util.CropFocus
import dev.tachyon.android.data.Art
import dev.tachyon.android.data.Focus
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CropFocusTest {
    private val wide = 16f / 9f
    private val phone = 9f / 19.5f

    @Test fun faceNearTheLeftOfAPhoneCrop() {
        // a 9:19.5 phone shows 25.96 % of a 16:9 picture; focus 0.2 puts the window at 0.0702 of 0.7404
        val (x, y) = CropFocus.position(0.2f, 0.4f, wide, phone)
        assertEquals(0.0948f, x, 0.002f)
        assertEquals(0.5f, y, 0f)
        assertEquals(-0.8104f, CropFocus.bias(x), 0.004f)
    }

    @Test fun centreStaysCentred() {
        assertEquals(0.5f, CropFocus.position(0.5f, 0.5f, wide, phone).first, 1e-5f)
    }

    @Test fun stopsAtTheEdges() {
        assertEquals(0f, CropFocus.position(0.02f, 0.5f, wide, phone).first, 0f)
        assertEquals(1f, CropFocus.position(0.99f, 0.5f, wide, phone).first, 0f)
    }

    @Test fun wideBoxCropsTopAndBottom() {
        // 2.4:1 over 16:9 shows 74.07 % of the height; focus 0.6 wants the window at 0.2296 of 0.2593
        val (x, y) = CropFocus.position(0.9f, 0.6f, wide, 2.4f)
        assertEquals(0.5f, x, 0f)
        assertEquals(0.8855f, y, 0.002f)
        assertEquals(0f, CropFocus.position(0.9f, 0.3f, wide, 2.4f).second, 0f)
    }

    @Test fun nothingCroppedOrUnknownSizesStayCentred() {
        assertEquals(0.5f to 0.5f, CropFocus.position(0.1f, 0.1f, wide, wide))
        assertEquals(0.5f to 0.5f, CropFocus.position(0.1f, 0.1f, 0f, 1f))
    }

    @Test fun artReadsTheFocusPointAndOlderServersWithoutOne() {
        val json = Json { ignoreUnknownKeys = true; explicitNulls = false }
        val with = json.decodeFromString<Art>("""{"backdrop":"/api/v1/art/b","bg":"#111111","ink":"#eeeeee","backdropFocus":{"x":0.703,"y":0.324}}""")
        assertEquals(Focus(0.703f, 0.324f), with.backdropFocus)
        assertNull(json.decodeFromString<Art>("""{"backdrop":"/api/v1/art/b","bg":"#111111","ink":"#eeeeee"}""").backdropFocus)
    }
}
