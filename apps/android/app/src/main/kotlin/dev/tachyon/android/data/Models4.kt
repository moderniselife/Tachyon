package dev.tachyon.android.data

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement

// ---- chapters and loudness (PlaySession.chapters / PlaySession.loudness) ----

@Serializable
data class Chapter(val startMs: Long, val endMs: Long = 0, val title: String? = null)

@Serializable
data class Loudness(val integratedLufs: Double = 0.0, val truePeakDb: Double = 0.0, val gainDb: Double = 0.0)

// ---- OpenSubtitles ----

@Serializable
data class SubtitlesStatus(val enabled: Boolean = false)

@Serializable
data class SubtitleHit(
    val osFileId: Long,
    val language: String = "",
    val release: String = "",
    val downloads: Long = 0,
    val hearingImpaired: Boolean = false,
    val machineTranslated: Boolean = false,
    val aiTranslated: Boolean = false,
    val trusted: Boolean = false,
    val fps: Double? = null,
)

@Serializable
data class SubtitleHits(val items: List<SubtitleHit> = emptyList())

@Serializable
data class SubtitleDownloadBody(val osFileId: Long, val language: String, val fileId: String? = null, val label: String? = null)

/** `saved` is a flag or a count, `resetTime` a timestamp: kept loose, the app only needs the call to succeed. */
@Serializable
data class SubtitleDownload(val saved: JsonElement? = null, val remaining: Int? = null, val resetTime: JsonElement? = null)

@Serializable
data class Preferences(val subtitleLanguage: String? = null)

// ---- Requests (Seerr) ----

@Serializable
data class RequestsStatus(val enabled: Boolean = false, val canRequest: Boolean = false)

@Serializable
data class RequestHit(
    val mediaType: String,
    val tmdbId: Long,
    val title: String,
    val year: Int? = null,
    val overview: String? = null,
    val poster: String? = null,
    val status: String = "none",
    val titleId: String? = null,
)

@Serializable
data class RequestHits(val items: List<RequestHit> = emptyList())

@Serializable
data class MediaRequest(
    val id: String,
    val user: String = "",
    val mediaType: String = "movie",
    val tmdbId: Long = 0,
    val title: String,
    val year: Int? = null,
    val poster: String? = null,
    val seasons: List<Int>? = null,
    val status: String = "pending",
    val createdAt: String = "",
    val titleId: String? = null,
)

@Serializable
data class MediaRequests(val items: List<MediaRequest> = emptyList())

@Serializable
data class CreateRequestBody(val mediaType: String, val tmdbId: Long, val seasons: List<Int>? = null)

@Serializable
data class CreatedRequest(val id: String = "", val title: String = "", val status: String = "")
