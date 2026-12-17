package dev.tachyon.android

import dev.tachyon.android.data.ApiErrorEnvelope
import dev.tachyon.android.data.HistoryImportText
import dev.tachyon.android.data.HistoryImports
import dev.tachyon.android.data.TachyonJson
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class HistoryImportTest {
    @Test
    fun readsStatusAndDescribesIt() {
        val s = TachyonJson.decodeFromString(
            HistoryImports.serializer(),
            """{"running":false,"last":{"source":"netflix","rows":900,"titles":240,"matched":212,"notFound":28,"inLibrary":31,"markedWatched":40,"at":"x"},"sources":[{"source":"netflix","titles":212,"lastWatched":null}]}""",
        )
        assertEquals(212, s.sources.first().titles)
        assertEquals("Found 212 of 240 titles. 31 are on this server; 40 films and episodes marked watched.", HistoryImportText.describe(s.last!!))
        val running = TachyonJson.decodeFromString(HistoryImports.serializer(), """{"running":true,"done":3,"total":10}""")
        assertTrue(running.running)
        assertEquals(emptyList<Any>(), running.sources)
    }

    @Test
    fun theUploadCarriesTheMode() {
        val add = TachyonJson.encodeToString(dev.tachyon.android.data.HistoryUpload.serializer(), dev.tachyon.android.data.HistoryUpload("netflix", "t"))
        assertTrue(add, !add.contains("replace"))
        val replace = TachyonJson.encodeToString(dev.tachyon.android.data.HistoryUpload.serializer(), dev.tachyon.android.data.HistoryUpload("netflix", "t", null, "replace"))
        assertTrue(replace, replace.contains("\"mode\":\"replace\""))
    }

    @Test
    fun knowsANetflixFileAndReadsWhichProfilesToPick() {
        assertEquals("netflix", HistoryImportText.source("NetflixViewingHistory.csv", ""))
        assertEquals("netflix", HistoryImportText.source("history.csv", "﻿\"Title\",\"Date\"\n"))
        assertEquals("csv", HistoryImportText.source("mine.csv", "name,watched\n"))
        val e = TachyonJson.decodeFromString(
            ApiErrorEnvelope.serializer(),
            """{"error":{"code":"choose_profile","message":"Pick","data":{"profiles":["Joe","Kids"]}}}""",
        )
        assertEquals(listOf("Joe", "Kids"), e.error?.data?.profiles)
    }
}
