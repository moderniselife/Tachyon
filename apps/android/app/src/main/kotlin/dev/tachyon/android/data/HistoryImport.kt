package dev.tachyon.android.data

import kotlinx.serialization.Serializable

// Watch history from other services: a Netflix viewing-history download (or any CSV with a title
// column) goes to the server, which matches it to TMDB in the background. It shapes suggestions,
// and what's on the server is marked watched. See docs/api.md, "Watch history from other services".

@Serializable
data class HistoryImportResult(
    val source: String = "",
    val rows: Int = 0,
    val titles: Int = 0,
    val matched: Int = 0,
    val notFound: Int = 0,
    val inLibrary: Int = 0,
    val markedWatched: Int = 0,
)

@Serializable
data class HistoryImportSource(val source: String = "", val titles: Int = 0)

@Serializable
data class HistoryImports(
    val running: Boolean = false,
    val done: Int? = null,
    val total: Int? = null,
    val last: HistoryImportResult? = null,
    val error: String? = null,
    val sources: List<HistoryImportSource> = emptyList(),
)

@Serializable
data class HistoryUpload(val source: String, val text: String, val profileName: String? = null, val mode: String = "add")

object HistoryImportText {
    /** "Netflix", "Trakt", "A CSV file". */
    fun sourceName(s: String) = when (s) {
        "netflix" -> "Netflix"
        "trakt" -> "Trakt"
        else -> "A CSV file"
    }

    private fun n(k: Int, one: String, many: String) = "$k ${if (k == 1) one else many}"

    /** One line for a finished import (the same words as the web app). */
    fun describe(r: HistoryImportResult): String {
        val found = "Found ${if (r.notFound == 0) n(r.titles, "title", "titles") else "${r.titles - r.notFound} of ${n(r.titles, "title", "titles")}"}."
        if (r.inLibrary == 0) return "$found None are on this server yet; they shape what Search suggests you request."
        val here = "${r.inLibrary} ${if (r.inLibrary == 1) "is" else "are"} on this server"
        return if (r.markedWatched > 0) "$found $here; ${n(r.markedWatched, "film or episode", "films and episodes")} marked watched." else "$found $here."
    }

    /** "netflix" for Netflix's files (by name or their first column), otherwise "csv". */
    fun source(fileName: String, text: String): String {
        val name = fileName.lowercase()
        if ("netflix" in name || "viewingactivity" in name) return "netflix"
        val first = text.take(40).lowercase().replace("﻿", "").replace("\"", "")
        return if (first.startsWith("title,") || first.startsWith("profile name,")) "netflix" else "csv"
    }
}
