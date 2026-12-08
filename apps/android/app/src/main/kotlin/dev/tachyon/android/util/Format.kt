package dev.tachyon.android.util

import androidx.compose.ui.graphics.Color
import dev.tachyon.android.data.TitleCard
import kotlin.math.max

object Format {
    /** 3_725_000 -> "1:02:05"; 125_000 -> "2:05" */
    fun clock(ms: Long): String {
        val total = max(0L, ms) / 1000
        val h = total / 3600
        val m = (total % 3600) / 60
        val s = total % 60
        return if (h > 0) "%d:%02d:%02d".format(h, m, s) else "%d:%02d".format(m, s)
    }

    /** 7_860_000 -> "2h 11m"; 1_500_000 -> "25m" */
    fun runtime(ms: Long?): String? {
        if (ms == null || ms <= 0) return null
        val mins = (ms / 60_000).toInt()
        return if (mins >= 60) "${mins / 60}h ${mins % 60}m".replace(" 0m", "") else "${mins}m"
    }

    /** "14 min left" from duration and position, or null. */
    fun left(durationMs: Long?, positionMs: Long?): String? {
        if (durationMs == null || positionMs == null || durationMs <= 0) return null
        val mins = max(1L, (durationMs - positionMs + 59_999) / 60_000)
        return "$mins min left"
    }

    fun badgeLabel(badge: String?): String? = when (badge) {
        "binge-ready" -> "Binge Ready"
        "new-episode" -> "New Episode"
        "new-series" -> "New Series"
        "returning" -> "Returning"
        "ended" -> "Ended"
        else -> null
    }

    /** "S02 E05 · 14 min left" style subtitle for continue-watching cards. */
    fun episodeLine(c: TitleCard): String {
        val parts = listOfNotNull(c.code?.takeIf { it.isNotBlank() }, left(c.durationMs, c.positionMs))
        return if (parts.isEmpty()) c.meta else parts.joinToString(" · ")
    }

    fun parseColor(hex: String?, fallback: Color): Color {
        if (hex.isNullOrBlank()) return fallback
        val h = hex.trim().removePrefix("#")
        return try {
            when (h.length) {
                3 -> Color(("ff" + h.map { "$it$it" }.joinToString("")).toLong(16))
                6 -> Color(("ff$h").toLong(16))
                8 -> Color(h.toLong(16))
                else -> fallback
            }
        } catch (_: NumberFormatException) {
            fallback
        }
    }
}

object TrackLabels {
    /** "English · Dolby Digital 5.1" style label for audio/subtitle pickers. */
    fun label(language: String?, title: String?, codecMime: String?, channels: Int?, fallback: String): String {
        val lang = language?.takeIf { it.isNotBlank() && it != "und" }?.let {
            val name = java.util.Locale.forLanguageTag(it).getDisplayLanguage(java.util.Locale.ENGLISH)
            name.takeIf { n -> n.isNotBlank() && !n.equals(it, ignoreCase = true) } ?: it
        }
        val codec = codecMime?.let(::codecName)
        val ch = when (channels) { null, 0, -1 -> null; 1 -> "Mono"; 2 -> "Stereo"; 6 -> "5.1"; 8 -> "7.1"; else -> "${channels}ch" }
        val parts = listOfNotNull(lang, title?.takeIf { it.isNotBlank() && !it.equals(lang, true) }, listOfNotNull(codec, ch).joinToString(" ").takeIf { it.isNotBlank() })
        return parts.joinToString(" · ").ifBlank { fallback }
    }

    fun codecName(mime: String): String? = when (mime.lowercase()) {
        "audio/ac3" -> "Dolby Digital"
        "audio/eac3", "audio/eac3-joc" -> "Dolby Digital+"
        "audio/true-hd" -> "TrueHD"
        "audio/vnd.dts" -> "DTS"
        "audio/vnd.dts.hd" -> "DTS-HD"
        "audio/mp4a-latm" -> "AAC"
        "audio/opus" -> "Opus"
        "audio/flac" -> "FLAC"
        "audio/mpeg" -> "MP3"
        "application/x-subrip" -> "SRT"
        "text/vtt" -> "VTT"
        "text/x-ssa" -> "ASS"
        "application/pgs" -> "PGS"
        else -> null
    }
}
