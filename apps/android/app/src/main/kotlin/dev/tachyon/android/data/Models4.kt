package dev.tachyon.android.data

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement

// ---- chapters and loudness (PlaySession.chapters / PlaySession.loudness) ----

@Serializable
data class Chapter(val startMs: Long, val endMs: Long = 0, val title: String? = null)

@Serializable
data class Loudness(val integratedLufs: Double = 0.0, val truePeakDb: Double = 0.0, val gainDb: Double = 0.0)

// ---- subtitle search ----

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
    /** "OpenSubtitles", "SubDL", "Gestdown" or "SubSource"; null from older servers. */
    val provider: String? = null,
)

@Serializable
data class SubtitleHits(val items: List<SubtitleHit> = emptyList())

@Serializable
data class SubtitleDownloadBody(val osFileId: Long, val language: String, val fileId: String? = null, val label: String? = null)

/** `saved` is a flag or a count, `resetTime` a timestamp: kept loose, the app only needs the call to succeed. */
@Serializable
data class SubtitleDownload(val saved: JsonElement? = null, val remaining: Int? = null, val resetTime: JsonElement? = null)

@Serializable
data class Preferences(
    val subtitleLanguage: String? = null, val autoSubtitles: Boolean = false, val noKids: Boolean = false,
    /** AI dub: the language this profile wants (a tag such as "ar-EG"), null for none, and how it is mixed ("duck" or "voice"). */
    val dubLanguage: String? = null, val dubMix: String = "duck",
)

// ---- AI dubbing (GET /ai/dub/languages, POST /ai/dub/start, GET /ai/dub/{session}/status) ----

@Serializable
data class DubLanguage(val code: String, val name: String = "", val voice: String? = null)

@Serializable
data class DubMixInfo(val id: String, val name: String = "")

@Serializable
data class DubPreferred(val language: String? = null, val mix: String = "duck")

/** What this profile may be dubbed into. `enabled` is false when dubbing is off, not set up, or a kids profile the owner keeps it from. */
@Serializable
data class DubLanguages(
    val enabled: Boolean = false,
    val languages: List<DubLanguage> = emptyList(),
    val mixes: List<DubMixInfo> = emptyList(),
    val preferred: DubPreferred = DubPreferred(),
    val kidsBlocked: Boolean = false,
)

/** `state`: off | idle | preparing | ready | stopped (monthly budget used up) | failed. */
@Serializable
data class DubStatus(
    val state: String = "off",
    val leadSecs: Double = 0.0,
    val etaSecs: Double? = null,
    val error: String? = null,
    val language: String? = null,
    val mix: String? = null,
    val reloadPlaylist: Boolean = false,
)

@Serializable
data class DubStartBody(val session: String, val language: String, val mix: String? = null, val positionMs: Long? = null)

// ---- Requests (Seerr) ----

@Serializable
data class RequestsStatus(val enabled: Boolean = false, val canRequest: Boolean = false, val music: Boolean = false, val books: Boolean = false)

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
    /** Where its download is; older servers send none. */
    val progress: RequestProgress? = null,
)

/** Episodes of a series request that the library has. */
@Serializable
data class EpisodeCounts(val done: Int = 0, val total: Int = 0)

/**
 * How far a request's download is (the server's `progress`, on films and shows, music and books).
 * Everything but [state] and [label] can be missing: no SchroDrive progress feed, or an older server.
 */
@Serializable
data class RequestProgress(
    /** waiting, searching, failed, sent, queued, downloading, copying, available. */
    val state: String = "sent",
    /** Ready to show: "Queued at Real-Debrid", "Downloading", "Ready at Real-Debrid, adding it to the library". */
    val label: String = "",
    /** 0 to 100. */
    val percent: Double? = null,
    val speedBps: Double? = null,
    val etaSecs: Double? = null,
    val episodes: EpisodeCounts? = null,
)

@Serializable
data class MediaRequests(val items: List<MediaRequest> = emptyList())

@Serializable
data class CreateRequestBody(val mediaType: String, val tmdbId: Long, val seasons: List<Int>? = null, val episodes: List<EpisodeRef>? = null)

@Serializable
data class BackdropPosters(val posters: List<String> = emptyList())

/** `GET /titles/{id}/missing`: seasons the library doesn't have, aired or not out yet. */
@Serializable
data class MissingReport(
    val tmdbId: Long = 0,
    val seasons: List<MissingSeason> = emptyList(),
    val upcomingSeasons: List<UpcomingSeason> = emptyList(),
    val requested: RequestedParts = RequestedParts(),
) {
    fun isRequested(season: Int) = requested.all || season in requested.seasons
    fun isEpisodeRequested(season: Int, episode: Int) = isRequested(season) || EpisodeRef(season, episode) in requested.episodes
}

@Serializable
data class MissingSeason(
    val number: Int,
    val name: String? = null,
    val airDate: String? = null,
    val episodeCount: Int = 0,
    val haveCount: Int = 0,
    val wholeSeasonMissing: Boolean = false,
    /** The aired episodes the library doesn't have. */
    val missing: List<MissingEpisode> = emptyList(),
)

@Serializable
data class MissingEpisode(val episode: Int, val name: String? = null, val airDate: String? = null, val still: String? = null)

@Serializable
data class UpcomingSeason(val number: Int, val name: String? = null, val airDate: String? = null, val announced: Boolean = false)

@Serializable
data class RequestedParts(val all: Boolean = false, val seasons: List<Int> = emptyList(), val episodes: List<EpisodeRef> = emptyList())

@Serializable
data class CreatedRequest(val id: String = "", val title: String = "", val status: String = "")

// ---- Plex watch history (GET /plex-watch/status, POST /plex-watch/link/*) ----

@Serializable
data class PlexWatchStatus(
    val linked: Boolean = false,
    val username: String? = null,
    val sendToPlex: Boolean? = null,
    val syncing: Boolean? = null,
    val lastSyncAt: String? = null,
    val error: String? = null,
)

@Serializable
data class PlexLinkStart(val url: String = "", val code: String = "", val linkUrl: String = "https://plex.tv/link")

@Serializable
data class PlexLinkPoll(val status: String = "pending", val username: String? = null)
