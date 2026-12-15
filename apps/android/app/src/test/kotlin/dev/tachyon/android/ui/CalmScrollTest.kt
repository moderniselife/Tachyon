package dev.tachyon.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class CalmScrollTest {
    @Test fun anOnScreenItemDoesntMoveThePage() {
        // a card in a row that sits mid-screen: no vertical scroll, however often it's asked
        assertEquals(0f, calmScrollDistance(400f, 300f, 1080f))
        assertEquals(0f, calmScrollDistance(400f, 300f, 1080f))
    }

    @Test fun anItemOffTheEdgeComesJustBackIn() {
        // bottom edge 1100 past 1080-129.6: scroll by the overhang
        assertEquals(1100f - (1080f - 129.6f), calmScrollDistance(800f, 300f, 1080f), 0.01f)
        assertEquals(-20f - 129.6f, calmScrollDistance(-20f, 300f, 1080f), 0.01f)
    }

    @Test fun aTallItemAlreadyShowingStaysPut() {
        assertEquals(0f, calmScrollDistance(200f, 2000f, 1080f))
        assertEquals(-100f - 129.6f, calmScrollDistance(-100f, 2000f, 1080f), 0.01f)
    }
}
