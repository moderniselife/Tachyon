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
)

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
data class HomeData(val hero: Hero? = null, val rows: List<Row> = emptyList())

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
    val overview: String? = null,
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
)

@Serializable
data class Page<T>(val items: List<T> = emptyList(), val nextCursor: String? = null)

@Serializable
data class SearchResult(val items: List<TitleCard> = emptyList())

@Serializable
data class PlayTrack(
    val index: Int,
    val type: String, // video | audio | subtitle
    val codec: String = "",
    val language: String? = null,
    val title: String? = null,
    val default: Boolean = false,
)

@Serializable
data class VideoInfo(
    val codec: String = "",
    val width: Int? = null,
    val height: Int? = null,
    val bitrateKbps: Int? = null,
)

/** External/side-car subtitle offered by the server (future; absent today). */
@Serializable
data class SubtitleRef(
    val url: String,
    val format: String? = null, // srt | vtt | ass
    val mime: String? = null,
    val language: String? = null,
    val title: String? = null,
    val default: Boolean = false,
)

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
    // Future transcode/remux decision fields (server may omit them today).
    val method: String? = null, // direct | remux | transcode
    val hlsUrl: String? = null,
    val subtitles: List<SubtitleRef> = emptyList(),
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
)

@Serializable
data class User(val id: String, val name: String, val admin: Boolean = false)

@Serializable
data class Profile(val id: String, val name: String, val color: String? = null)

@Serializable
data class LoginResponse(val token: String, val user: User, val profiles: List<Profile> = emptyList())

@Serializable
data class SetupNeeded(val needed: Boolean = false)

@Serializable
data class Credentials(val username: String, val password: String)

@Serializable
data class ProgressBody(val positionMs: Long, val paused: Boolean = false)

@Serializable
data class StopBody(val positionMs: Long)

@Serializable
data class ApiErrorBody(val code: String = "", val message: String = "")

@Serializable
data class ApiErrorEnvelope(val error: ApiErrorBody? = null)

// ---- capability profile (sent with POST /titles/{id}/play) ----

@Serializable
data class DeviceProfile(
    val containers: List<String>,
    val videoCodecs: List<String>,
    val audioCodecs: List<String>,
    val maxHeight: Int,
    val hdr: List<String>,
    val subtitles: List<String>,
    val hls: Boolean,
)

@Serializable
data class PlayRequest(val profile: DeviceProfile)

object LibraryFilters {
    val all = listOf("all" to "All", "unwatched" to "Unwatched", "in-progress" to "In progress", "binge-ready" to "Binge ready", "returning" to "Returning")
    val sorts = listOf("added" to "Recently added", "title" to "Title", "year" to "Year", "released" to "Released")
}
