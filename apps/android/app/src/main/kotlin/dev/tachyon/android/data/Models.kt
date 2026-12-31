package dev.tachyon.android.data

import kotlinx.serialization.Serializable

// Mirrors docs/api.md (client API v1). Unknown keys are ignored; optional/new fields default.

@Serializable
data class Art(
    val poster: String? = null,
    val backdrop: String? = null,
    val thumb: String? = null,
    val bg: String = "#1A1E2A",
    val ink: String = "#F2F4F8",
    /** Where to keep in view when the backdrop is cropped (faces, else the busiest part); null: centre. */
    val backdropFocus: Focus? = null,
)

/** A point on a picture, [x] and [y] from 0 (left, top) to 1 (right, bottom). */
@Serializable
data class Focus(val x: Float, val y: Float)

/**
 * TitleCard and EpisodeCard share one class: the episode-only fields are null/default on other
 * kinds. Use [isEpisode] to tell them apart.
 */
@Serializable
data class TitleCard(
    val id: String,
    val kind: String = "movie", // movie | show | season | episode
    val title: String,
    val year: Int? = null,
    val badge: String? = null,
    val art: Art = Art(),
    val meta: String = "",
    val progress: Double? = null,
    val playable: Boolean = true,
    val number: Int? = null,
    // episode fields
    val showId: String? = null,
    val showTitle: String? = null,
    val seasonNumber: Int? = null,
    val episodeNumber: Int? = null,
    val absoluteNumber: Int? = null,
    val code: String? = null,
    val durationMs: Long? = null,
    val positionMs: Long? = null,
    val watched: Boolean = false,
    val ready: Boolean = false,
    val overview: String? = null,
    /** The overview with its formatting (newer servers). */
    @Serializable(with = LenientRichBlocks::class) val overviewRich: List<RichBlock>? = null,
    /** TMDB's score for an episode, out of 10. */
    val rating: Double? = null,
    /** Directors, writers and guest stars of an episode. */
    val credits: EpisodeCredits? = null,
    /** On Discover: why it's there ("Because you liked Severance"). */
    val reason: String? = null,
    /** On a play session's next-episode card: why it isn't simply the next number ("Episode 6 isn't available, so it was skipped. Now on S1E7."). */
    val note: String? = null,
) {
    val isEpisode: Boolean get() = kind == "episode"
}

typealias EpisodeCard = TitleCard

@Serializable
data class Hero(
    val id: String,
    val kind: String = "movie",
    val title: String,
    val year: Int? = null,
    val badge: String? = null,
    val art: Art = Art(),
    val meta: String = "",
    val progress: Double? = null,
    val playable: Boolean = true,
    val overview: String? = null,
    val label: String = "",
    val next: EpisodeCard? = null,
)

@Serializable
data class Row(
    val id: String,
    val title: String,
    val style: String = "poster", // landscape | poster
    val items: List<TitleCard> = emptyList(),
) {
    val landscape: Boolean get() = style == "landscape"
}

@Serializable
data class HomeData(
    val hero: Hero? = null,
    val rows: List<Row> = emptyList(),
    val charts: List<Chart> = emptyList(),
    /** Row id → what Home says about it (a line, a category, card labels, titles to request). */
    val about: Map<String, RowAbout> = emptyMap(),
    val moods: Moods? = null,
    val band: Band? = null,
)

@Serializable
data class Library(
    val id: String,
    val name: String,
    val kind: String = "movies",
    val count: Long = 0,
    val countLabel: String = "",
)

@Serializable
data class TitleDetail(
    val id: String,
    val kind: String = "movie",
    val title: String,
    val year: Int? = null,
    val badge: String? = null,
    val art: Art = Art(),
    val meta: String = "",
    val progress: Double? = null,
    val playable: Boolean = true,
    /** Watched by this profile (a film or episode played, a show or season with every episode). */
    val watched: Boolean = false,
    val overview: String? = null,
    @Serializable(with = LenientRichBlocks::class) val overviewRich: List<RichBlock>? = null,
    val genres: List<String> = emptyList(),
    val runtimeMs: Long? = null,
    val firstAired: String? = null,
    val lastAired: String? = null,
    val seasonCount: Int? = null,
    val episodeCount: Int? = null,
    val readyCount: Int? = null,
    val tags: List<String> = emptyList(),
    val next: EpisodeCard? = null,
    val seasons: List<TitleCard> = emptyList(),
    val inWatchlist: Boolean = false,
    val favorite: Boolean = false,
    val userRating: Int? = null,
    val rating: Double? = null,
    /** TMDB, IMDb, Rotten Tomatoes and Metacritic, as far as the server has them. */
    val ratings: ExternalRatings? = null,
    /** Every available copy of a movie or episode, best first. */
    val versions: List<Version> = emptyList(),
    /** Tagline, status, networks, studios, languages, countries and the IMDb id; empty on older servers. */
    val facts: TitleFacts = TitleFacts(),
    /** Age rating per country (PG-13, TV-MA...); empty on an older server or when there is none. */
    val certifications: Map<String, String> = emptyMap(),
)

/** One playable copy (file) of a title; see "Versions, editions and picking" in docs/api.md. */
@Serializable
data class Version(
    val fileId: String,
    val label: String = "",
    val edition: String? = null,
    val source: String? = null,
    val storage: String = "",
    val size: Long = 0,
    val score: Int = 0,
    val resolution: Int? = null,
    val hdr: String? = null,
    val videoCodec: String? = null,
    val audioChannels: Int? = null,
    val atmos: Boolean = false,
    val bitrateKbps: Int? = null,
    val preferred: Boolean = false,
)

@Serializable
data class Page<T>(val items: List<T> = emptyList(), val nextCursor: String? = null)

/** `hidden`: search matches left out of `items` only because they sit in a category this profile hid. */
@Serializable
data class SearchResult(val items: List<TitleCard> = emptyList(), val hidden: List<TitleCard> = emptyList())

@Serializable
data class PlayTrack(
    val index: Int,
    val type: String, // video | audio | subtitle
    val codec: String = "",
    val language: String? = null,
    val title: String? = null,
    val default: Boolean = false,
    /** "ai-dub" for a dubbed sound the server makes while you watch; null for the file's own tracks. */
    val generated: String? = null,
    val state: String? = null,
)

@Serializable
data class VideoInfo(
    val codec: String = "",
    val width: Int? = null,
    val height: Int? = null,
    val bitrateKbps: Int? = null,
)

/** Where the start of a play is (`GET /sessions/{id}/start`); the labels come from the server so every app says the same. */
@Serializable
data class StartStage(val stage: Int = 0, val steps: Int = 0, val label: String = "", val ready: Boolean = false) {
    /** "Step 2 of 3 · Fetching the first part"; null when the server gave nothing usable (the plain spinner stays). */
    fun line(): String? = if (stage in 1..steps && label.isNotBlank()) "Step $stage of $steps \u00b7 $label" else null
}

@Serializable
data class PlaySession(
    val id: String,
    val title: TitleCard,
    val url: String,
    val mime: String = "video/mp4",
    val container: String = "other",
    val startMs: Long = 0,
    val durationMs: Long? = null,
    val ready: Boolean = false,
    val tracks: List<PlayTrack> = emptyList(),
    val video: VideoInfo? = null,
    val sourceLabel: String = "",
    val next: EpisodeCard? = null,
    val method: String = "direct", // direct | remux | transcode
    val hlsUrl: String? = null,
    val reasons: List<String> = emptyList(),
    /** One plain sentence about what is being converted and why; null when nothing is. */
    val note: String? = null,
    val subtitles: List<SubtitleTrack> = emptyList(),
    val markers: Markers? = null,
    val trickplay: TrickplayManifest? = null,
    /** The file being played (one of [versions]). */
    val fileId: String? = null,
    /** All versions of the title when there is more than one. */
    val versions: List<Version> = emptyList(),
    val chapters: List<Chapter> = emptyList(),
    val loudness: Loudness? = null,
    /** What picture quality plays and what else is on offer; null from an older server or for a file sent as it is. */
    val quality: PlayQuality? = null,
) {
    /** The URL to hand the player: HLS whenever the server did not choose direct play. */
    val playbackUrl: String get() = if (method != "direct" && !hlsUrl.isNullOrBlank()) hlsUrl else url
    val isHls: Boolean get() = method != "direct" && !hlsUrl.isNullOrBlank()
}

/** Millisecond positions; each field is absent when unknown. */
@Serializable
data class Markers(val introStartMs: Long? = null, val introEndMs: Long? = null, val creditsStartMs: Long? = null)

/** One thumbnail every [intervalMs], row by row in [columns] x [rows] sheets. */
@Serializable
data class TrickplayManifest(
    val intervalMs: Long,
    val tileWidth: Int,
    val tileHeight: Int,
    val columns: Int,
    val rows: Int,
    val thumbCount: Int,
    val sheetCount: Int,
    val sheetUrl: String,
)

@Serializable
data class SubtitleTrack(
    val index: Int,
    val language: String? = null,
    val title: String? = null,
    val codec: String = "",
    val url: String,
    val external: Boolean = false,
    val forced: Boolean = false,
    val default: Boolean = false,
)

@Serializable
data class SourceStatus(val name: String, val online: Boolean = false, val latencyMs: Int? = null)

@Serializable
data class ServerStatus(
    val version: String = "",
    val indexedBytes: Long? = null,
    val totalBytes: Long = 0,
    val indexedFiles: Long? = null,
    val totalFiles: Long? = null,
    val sources: List<SourceStatus> = emptyList(),
    val medianStartMs: Long? = null,
    /** Tachyon's own Chromecast receiver, when the admin registered one. */
    val castAppId: String? = null,
)

@Serializable
data class User(val id: String, val name: String, val admin: Boolean = false)

@Serializable
data class Profile(val id: String, val name: String, val color: String? = null, val icon: String? = null, val hasPin: Boolean = false, val maxRating: String? = null, val isDefault: Boolean = false)

@Serializable
data class LoginResponse(val token: String, val user: User, val profiles: List<Profile> = emptyList())

@Serializable
data class SetupNeeded(val needed: Boolean = false)

/** What `GET /auth/invite/{code}` says about a usable invite. */
@Serializable
data class InviteInfo(val valid: Boolean = false, val serverName: String? = null)

@Serializable
data class Credentials(val username: String, val password: String, val code: String? = null)

@Serializable
data class ProgressBody(val positionMs: Long, val paused: Boolean = false)

@Serializable
data class StopBody(val positionMs: Long)

@Serializable
data class ApiErrorBody(val code: String = "", val message: String = "", val data: ApiErrorData? = null)

/** Machine-readable details with an error: the profiles to pick from (`choose_profile`). */
@Serializable
data class ApiErrorData(val profiles: List<String> = emptyList())

@Serializable
data class ApiErrorEnvelope(val error: ApiErrorBody? = null)

// ---- capability profile (sent with POST /titles/{id}/play) ----

@Serializable
data class DeviceProfile(
    val containers: List<String>,
    val videoCodecs: List<String>,
    val audioCodecs: List<String>,
    val maxHeight: Int,
    val hdr: Boolean,
    val subtitles: List<String>,
    val hls: Boolean,
    /** 10-bit, 4:2:2 and 4:4:4 H.264 must be converted: this device's decoders take the ordinary kind only. */
    val hardwareH264Only: Boolean = false,
    /** 2 = "play me stereo": the server mixes surround down itself and keeps voices at full level (a player's own downmix makes them about 8 dB quieter). Null keeps surround as it is. */
    val maxAudioChannels: Int? = null,
)

@Serializable
data class PlayRequest(
    val profile: DeviceProfile,
    val audioIndex: Int? = null,
    val subtitleIndex: Int? = null,
    val startMs: Long? = null,
    /** Play exactly this version (a [Version.fileId]) instead of the best one. */
    val fileId: String? = null,
    /** `auto`, `original`, `high`, `medium` or `low` (see [QualityLogic]); null = the original. */
    val quality: String? = null,
    /** Set when following the server's advice to step down (its `cause`). */
    val qualityReason: String? = null,
)

/** The quality a session plays at. */
@Serializable
data class PlayQuality(
    val setting: String = "original",
    val level: String = "original",
    /** The server lowered it by advice (this player followed it). */
    val automatic: Boolean = false,
    val reason: String? = null,
    /** A plain sentence to show when [automatic]. */
    val message: String? = null,
    val options: List<QualityOption> = emptyList(),
)

@Serializable
data class QualityOption(val id: String, val label: String)

/** The answer to `POST /sessions/{id}/quality`. */
@Serializable
data class QualityAdvice(val action: String = "none", val level: String? = null, val cause: String? = null, val message: String? = null)

@Serializable
/** The player's own estimate of its line (kbit/s) and the picture buffered ahead (ms) go with the stalls. */
data class QualityReport(val stalls: Int, val bufferingMs: Long, val bandwidthKbps: Long? = null, val bufferAheadMs: Long? = null)

@Serializable
data class ProfileSelect(val profileId: String, val pin: String? = null)

object LibraryFilters {
    val all = listOf("all" to "All", "unwatched" to "Unwatched", "in-progress" to "In progress", "binge-ready" to "Binge ready", "returning" to "Returning")
    val sorts = listOf("added" to "Recently added", "title" to "Title", "year" to "Year", "released" to "Released", "rating" to "Top rated", "watched" to "Most watched")
}

@Serializable
data class WrongLanguageRequest(val made: Boolean = false, val status: String? = null, val why: String? = null)

/** What marking the wrong language did. */
@Serializable
data class WrongLanguageResult(val marked: Int = 0, val hidden: Boolean = false, val request: WrongLanguageRequest? = null) {
    fun summary(label: String): String {
        var s = if (marked == 0) "Nothing in $label was available to mark." else "Marked $label as the wrong language${if (hidden) " and hid it" else ""}."
        request?.let { r ->
            s += if (r.made) (if (r.status == "pending") " The English version was requested and is waiting for approval." else " The English version was requested.")
            else " " + (r.why ?: "It could not be requested.")
        }
        return s
    }
}
