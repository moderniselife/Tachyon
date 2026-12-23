package dev.tachyon.android.data

import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import kotlin.math.pow

/** Chapter maths, same rules as web/src/lib/chapters.ts. */
object ChapterLogic {
    /** The chapter playing at [ms], or -1. */
    fun at(chapters: List<Chapter>, ms: Long): Int {
        for (i in chapters.indices.reversed()) if (chapters[i].startMs <= ms) return i
        return -1
    }

    /** A chapter's name, numbered when it has none. */
    fun name(c: Chapter, i: Int): String = c.title?.trim().takeUnless { it.isNullOrEmpty() } ?: "Chapter ${i + 1}"

    /** Tick positions (0..1 of the duration) for chapter starts, skipping the first at 0. */
    fun ticks(chapters: List<Chapter>, durMs: Long): List<Float> {
        if (chapters.isEmpty() || durMs <= 0) return emptyList()
        return chapters.map { it.startMs.toDouble() / durMs }.filter { it > 0.005 && it < 0.995 }.map { it.toFloat() }
    }

    /** "Chapter name" for the scrub tooltip at [ms], or null with no chapters. */
    fun labelAt(chapters: List<Chapter>, ms: Long): String? = at(chapters, ms).takeIf { it >= 0 }?.let { name(chapters[it], it) }
}

/** The volume factor (0..1) that levels a title: loud titles are turned down, quiet ones left alone. */
object LoudnessLogic {
    fun factor(l: Loudness?, on: Boolean): Float {
        if (!on || l == null || !(l.gainDb < 0)) return 1f
        return 10.0.pow(l.gainDb / 20).coerceIn(0.05, 1.0).toFloat()
    }
}

/** OpenSubtitles helpers, same rules as web/src/lib/subtitles.ts. */
object SubtitleLogic {
    val languages: List<Pair<String, String>> = listOf(
        "en" to "English", "es" to "Spanish", "fr" to "French", "de" to "German", "it" to "Italian", "pt" to "Portuguese",
        "nl" to "Dutch", "sv" to "Swedish", "ru" to "Russian", "ja" to "Japanese", "ko" to "Korean", "zh" to "Chinese",
    )

    /** The language to search first: the profile's preferred subtitle language, else the device language, else English. */
    fun defaultLanguage(preferred: String?, deviceLanguage: String?): String {
        val p = preferred?.trim()?.lowercase().orEmpty()
        if (p.isNotEmpty()) return p
        val d = deviceLanguage?.trim()?.lowercase().orEmpty().substringBefore('-').substringBefore('_')
        return if (d.length in 2..3) d else "en"
    }

    /** The language list with [code] first when it is not one of the usual ones. */
    fun options(code: String): List<Pair<String, String>> =
        if (languages.any { it.first == code }) languages else listOf(code to code.uppercase()) + languages

    fun languageName(code: String): String = languages.firstOrNull { it.first == code }?.second ?: code.uppercase()

    /** Badges for a result, trusted first; machine and AI translations are flagged. */
    fun badges(h: SubtitleHit): List<String> = buildList {
        if (h.trusted) add("Trusted uploader")
        if (h.hearingImpaired) add("Hearing impaired")
        if (h.machineTranslated) add("Machine translated")
        if (h.aiTranslated) add("AI translated")
    }

    fun title(h: SubtitleHit): String = h.release.trim().ifEmpty { "Unnamed release" }

    /** `1 download`, `12,400 downloads`, with the frame rate when the uploader gave one. */
    fun meta(h: SubtitleHit): String {
        val n = java.text.NumberFormat.getIntegerInstance(java.util.Locale.US).format(h.downloads)
        val count = "$n download${if (h.downloads == 1L) "" else "s"}"
        val fps = h.fps ?: return count
        if (fps <= 0) return count
        val txt = java.math.BigDecimal(fps).setScale(3, java.math.RoundingMode.HALF_UP).stripTrailingZeros().toPlainString()
        return "$count · $txt fps"
    }

    fun isOpenSubtitlesTrack(t: SubtitleTrack): Boolean = t.index >= 2000 && (t.title ?: "").startsWith("OS ")

    /** The track a download added: an OpenSubtitles track not in the session before (the newest, if several). */
    fun pickDownloaded(before: Collection<Int>, after: List<SubtitleTrack>): SubtitleTrack? {
        val known = before.toSet()
        return after.filter { isOpenSubtitlesTrack(it) && it.index !in known }.lastOrNull()
    }

    fun errorMessage(e: Throwable): String = when {
        e is ApiException && e.status == 503 -> e.message.ifBlank { "The daily OpenSubtitles download limit is used up. Try again tomorrow." }
        e is ApiException && e.status == 404 -> "Subtitle search is not set up on this server."
        else -> e.message?.ifBlank { null } ?: "Something went wrong."
    }
}

/** Requests screen helpers. */
object RequestLogic {
    /** Labels for Seerr's status (search hits) and the request status (your requests). */
    fun statusLabel(status: String): String = when (status) {
        "none" -> "Not requested"
        "pending" -> "Waiting for approval"
        "processing", "sent" -> "Downloading"
        "searching" -> "Searching"
        "partial" -> "Partly available"
        "available" -> "Available"
        "approved" -> "Approved"
        "declined" -> "Declined"
        "failed" -> "Not found yet"
        else -> status.replaceFirstChar { it.uppercase() }
    }

    fun kindLabel(mediaType: String) = if (mediaType == "tv") "Series" else "Film"

    /** Whether a search hit can still be requested. */
    fun canRequest(h: RequestHit, canRequest: Boolean) = canRequest && h.titleId == null && h.status == "none"

    fun requestLabel(h: RequestHit) = if (h.mediaType == "tv") "Request all seasons" else "Request"

    /** `2019 · Series` */
    fun meta(year: Int?, mediaType: String): String = listOfNotNull(year?.toString(), kindLabel(mediaType)).joinToString(" · ")

    /** Only show the screen when the server says it is on. */
    fun visible(s: RequestsStatus?): Boolean = s?.enabled == true
}

/** Chromecast: profile and URL rules from web/src/lib/cast.ts. */
object CastLogic {
    const val APP_ID = "CC1AD845" // the Default Media Receiver
    const val PREFS = "tachyon_cast"
    const val KEY_APP_ID = "receiverAppId"

    /** The receiver to launch: the server's Tachyon receiver when it has one, else the Default Media Receiver. */
    fun receiverId(server: String?): String {
        val id = server?.trim()?.uppercase().orEmpty()
        return if (id.length == 8 && id.all { it in '0'..'9' || it in 'A'..'F' }) id else APP_ID
    }

    /** Remembers the server's receiver for the next start (Cast reads it once, as the app starts). */
    fun remember(context: android.content.Context, server: String?) {
        context.getSharedPreferences(PREFS, android.content.Context.MODE_PRIVATE).edit().putString(KEY_APP_ID, receiverId(server)).apply()
    }

    /** What a Chromecast plays; [uhd] adds HEVC and 2160p for devices that report 4K. */
    fun profile(uhd: Boolean = false) = DeviceProfile(
        containers = listOf("mp4", "ts"),
        videoCodecs = if (uhd) listOf("h264", "hevc") else listOf("h264"),
        audioCodecs = listOf("aac", "ac3", "eac3", "mp3"),
        maxHeight = if (uhd) 2160 else 1080,
        hdr = false,
        subtitles = listOf("vtt"),
        hls = true,
        hardwareH264Only = true,
    )

    /** Heuristic: the Cast SDK has no 4K flag, only the model name. */
    fun deviceSupportsUhd(model: String?): Boolean =
        !model.isNullOrBlank() && Regex("ultra|4k|google tv|chromecast with|nest hub max|shield|bravia|android tv", RegexOption.IGNORE_CASE).containsMatchIn(model) &&
            !Regex("audio", RegexOption.IGNORE_CASE).containsMatchIn(model)

    /** The receiver is on the LAN and cannot reach this device's localhost. */
    fun isLocalOrigin(origin: String): Boolean {
        val h = origin.toHttpUrlOrNull()?.host ?: return false
        return h == "localhost" || h == "127.0.0.1" || h == "::1" || h == "[::1]" || h.endsWith(".localhost")
    }

    /** `/api/v1/...` -> `https://host/api/v1/...`; with a token, added unless the URL already has one. */
    fun absoluteUrl(url: String, origin: String, token: String? = null): String {
        val base = origin.trimEnd('/').toHttpUrlOrNull()
        val u = base?.resolve(url) ?: url.toHttpUrlOrNull() ?: return url
        if (token.isNullOrEmpty() || u.queryParameter("token") != null) return u.toString()
        return u.newBuilder().addQueryParameter("token", token).build().toString()
    }

    data class Source(val url: String, val contentType: String, val hls: Boolean)

    /** What to load on the receiver. HLS sessions are credentialed by their id (no token); a direct URL needs the token. */
    fun source(s: PlaySession, origin: String, token: String?): Source =
        if (!s.hlsUrl.isNullOrBlank()) Source(absoluteUrl(s.hlsUrl, origin), "application/x-mpegURL", true)
        else Source(absoluteUrl(s.url, origin, token), s.mime.ifBlank { "video/mp4" }, false)

    /** Cast track ids are positive and unique; a subtitle index is not, so shift it by one. */
    fun trackId(subtitleIndex: Int) = subtitleIndex + 1

    data class TextTrack(val trackId: Int, val url: String, val language: String?, val name: String, val index: Int, val forced: Boolean)

    fun tracks(subs: List<SubtitleTrack>, origin: String): List<TextTrack> = subs.map { t ->
        TextTrack(trackId(t.index), absoluteUrl(t.url, origin), t.language, t.title ?: t.language?.uppercase() ?: "Subtitle ${t.index}", t.index, t.forced)
    }
}
