package dev.tachyon.android.data

import kotlinx.serialization.Serializable

// Collections, watchlist, playlists, queues, Live TV / DVR, music, photos and books.
// Mirrors docs/api.md; unknown keys are ignored and every optional field defaults.

// ---- collections, lists, queues ----

@Serializable
data class CollectionSummary(
    val id: String,
    val name: String,
    val description: String? = null,
    val kind: String = "manual", // smart | manual | tmdb
    val pinned: Boolean = false,
    val count: Int = 0,
    val art: List<Art> = emptyList(),
)

@Serializable
data class PlaylistSummary(
    val id: String,
    val name: String,
    val description: String? = null,
    val count: Int = 0,
    val durationMs: Long = 0,
    val art: List<Art> = emptyList(),
)

@Serializable
data class PlaylistItem(val itemId: String, val title: TitleCard)

@Serializable
data class PlaylistDetail(
    val id: String,
    val name: String,
    val description: String? = null,
    val count: Int = 0,
    val durationMs: Long = 0,
    val art: List<Art> = emptyList(),
    val items: List<PlaylistItem> = emptyList(),
)

@Serializable
data class PlayQueue(
    val id: String,
    val index: Int = 0,
    val count: Int = 0,
    val shuffle: Boolean = false,
    val items: List<TitleCard> = emptyList(),
)

@Serializable
data class QueueStep(val index: Int = 0, val count: Int = 0, val item: TitleCard? = null)

/** Body of POST /queues: exactly one source. */
@Serializable
data class QueueRequest(
    val playlistId: String? = null,
    val collectionId: String? = null,
    val titleId: String? = null,
    val titleIds: List<String>? = null,
    val shuffle: Boolean? = null,
    val startTitleId: String? = null,
    val startItemId: String? = null,
)

@Serializable data class IndexBody(val index: Int)
@Serializable data class CreatePlaylist(val name: String, val description: String? = null, val titleIds: List<String>? = null)
@Serializable data class TitleIdsBody(val titleIds: List<String>)

@Serializable
data class Marks(
    val watchlist: List<String> = emptyList(),
    val favorites: List<String> = emptyList(),
    val ratings: Map<String, Int> = emptyMap(),
)

// ---- Live TV and DVR ----

@Serializable
data class Programme(
    val id: String,
    val channelId: String = "",
    val start: String,
    val stop: String,
    val title: String,
    val subtitle: String? = null,
    val description: String? = null,
    val episodeNum: String? = null,
    val categories: List<String> = emptyList(),
    val icon: String? = null,
    val isNew: Boolean = false,
    val isPremiere: Boolean = false,
    val recordingId: String? = null,
    val recordingState: String? = null,
)

@Serializable
data class Channel(
    val id: String,
    val tunerId: String = "",
    val tunerName: String = "",
    val number: String = "",
    val name: String,
    val logo: String? = null,
    val hd: Boolean = false,
    val groupTitle: String? = null,
    val enabled: Boolean = true,
    val favourite: Boolean = false,
    val now: Programme? = null,
    val next: Programme? = null,
    /** Where this feed is for ("Brazil"), when its playlist says. */
    val region: String? = null,
    /** How reliably it starts, once it has been tried. */
    val health: ChannelHealth? = null,
    /** The network it belongs to (Seven, Pluto TV, IPTV.org). */
    val network: ChannelNetwork? = null,
)

/** A channel's network: its name and colour (#rrggbb; null means the viewer's accent). */
@Serializable
data class ChannelNetwork(val id: String = "", val name: String = "", val colour: String? = null)

/** How reliably a live channel starts: from people playing it and the server's own checks. */
@kotlinx.serialization.Serializable
data class ChannelHealth(val score: Double = 0.0, val samples: Int = 0, val label: String = "") {
    /** 0 red (10% or below) → 60 amber → 120 green (above 90%). */
    val hue: Float get() = (((score - 0.1) / 0.8).coerceIn(0.0, 1.0) * 120).toFloat()
    val text: String get() = "$label, ${Math.round(score * 100)}% of starts"
    /** Where the dot sits on the red → green bar, 0 to 1. */
    val position: Float get() = ((score - 0.1) / 0.8).coerceIn(0.0, 1.0).toFloat()
}

@Serializable
data class ChannelList(val items: List<Channel> = emptyList(), val total: Int? = null, val offset: Int? = null)

/** A network of channels (Seven, Pluto TV, IPTV.org), as the server groups them. */
@Serializable
data class LiveNetwork(
    val id: String,
    val name: String = "",
    val channelCount: Int = 0,
    /** #rrggbb; null means the viewer's accent colour. */
    val colour: String? = null,
    val logo: String? = null,
    val logoChannelId: String? = null,
    val onNowCount: Int = 0,
    /** Pictures of what is on now. */
    val thumbs: List<String> = emptyList(),
    /** A shelf's worth of its channels (on now with a picture first), when asked for. */
    val preview: List<Channel> = emptyList(),
    /** On a network's own page: how many channels match, and its categories. */
    val channels: List<Channel> = emptyList(),
    val total: Int? = null,
    val categories: List<LiveCategory> = emptyList(),
)

@Serializable
data class LiveCategory(val name: String = "", val count: Int = 0)

@Serializable
data class LiveNetworkList(val items: List<LiveNetwork> = emptyList())

@Serializable
data class LiveTuner(
    val id: String = "",
    val name: String = "",
    val tunerCount: Int = 0,
    val inUse: Int = 0,
    val recordings: Int = 0,
    val enabled: Boolean = true,
    val channels: Int = 0,
)

@Serializable
data class LiveStatus(
    val enabled: Boolean = false,
    val canPlay: Boolean = false,
    val canRecord: Boolean = false,
    val tuners: List<LiveTuner> = emptyList(),
)

@Serializable
data class GuideChannel(val channelId: String, val programmes: List<Programme> = emptyList())

@Serializable
data class Guide(val start: String = "", val end: String = "", val channels: List<GuideChannel> = emptyList())

@Serializable
data class Recording(
    val id: String,
    val ruleId: String? = null,
    val channelId: String? = null,
    val programmeId: String? = null,
    val channelName: String = "",
    val title: String,
    val subtitle: String? = null,
    val description: String? = null,
    val episodeNum: String? = null,
    val icon: String? = null,
    val isNew: Boolean = false,
    val start: String,
    val stop: String,
    val padBeforeSecs: Int = 0,
    val padAfterSecs: Int = 0,
    val state: String = "scheduled", // scheduled | conflict | recording | recorded | failed | cancelled
    val detail: String? = null,
    val filePath: String? = null,
    val sizeBytes: Long? = null,
    val titleId: String? = null,
    val startedAt: String? = null,
    val finishedAt: String? = null,
    val createdAt: String = "",
)

@Serializable
data class RecordingList(val items: List<Recording> = emptyList())

@Serializable
data class Rule(
    val id: String,
    val kind: String = "series",
    val title: String? = null,
    val keyword: String? = null,
    val channelId: String? = null,
    val newOnly: Boolean = false,
    val padBeforeSecs: Int = 0,
    val padAfterSecs: Int = 0,
    val keepLast: Int? = null,
    val enabled: Boolean = true,
    val createdAt: String = "",
)

@Serializable
data class RuleList(val items: List<Rule> = emptyList())

@Serializable
data class LivePlaySession(
    val id: String,
    val live: Boolean = true,
    val channel: Channel,
    val now: Programme? = null,
    val next: Programme? = null,
    val url: String = "",
    val hlsUrl: String = "",
    val mime: String = "application/vnd.apple.mpegurl",
    val method: String = "remux",
    val reasons: List<String> = emptyList(),
    val startMs: Long = 0,
    val durationMs: Long? = null,
)

@Serializable data class RecordProgramme(val programmeId: String)
@Serializable data class RuleFromProgramme(val programmeId: String, val kind: String? = null)

// ---- music ----

@Serializable
data class ArtistCard(
    val id: String,
    val name: String,
    val albumCount: Int = 0,
    val trackCount: Int = 0,
    val art: Art = Art(),
    val meta: String = "",
)

@Serializable
data class AlbumCard(
    val id: String,
    val title: String,
    val artist: String = "",
    val artistId: String? = null,
    val year: Int? = null,
    val genre: String? = null,
    val compilation: Boolean = false,
    val trackCount: Int = 0,
    val durationMs: Long = 0,
    val art: Art = Art(),
    val meta: String = "",
)

@Serializable
data class ArtistDetail(
    val id: String,
    val name: String,
    val albumCount: Int = 0,
    val trackCount: Int = 0,
    val art: Art = Art(),
    val meta: String = "",
    val albums: List<AlbumCard> = emptyList(),
)

@Serializable
data class TrackDto(
    val id: String,
    val title: String,
    val artist: String = "",
    val albumArtist: String = "",
    val artistId: String? = null,
    val album: String = "",
    val albumId: String? = null,
    val disc: Int = 1,
    val track: Int? = null,
    val durationMs: Long? = null,
    val codec: String? = null,
    val bitrateKbps: Int? = null,
    val sampleRate: Int? = null,
    val channels: Int? = null,
    val bitDepth: Int? = null,
    val year: Int? = null,
    val genre: String? = null,
    val art: String? = null,
)

@Serializable
data class AlbumDetail(
    val id: String,
    val title: String,
    val artist: String = "",
    val artistId: String? = null,
    val year: Int? = null,
    val genre: String? = null,
    val compilation: Boolean = false,
    val trackCount: Int = 0,
    val durationMs: Long = 0,
    val art: Art = Art(),
    val meta: String = "",
    val discs: Int = 1,
    val tracks: List<TrackDto> = emptyList(),
)

@Serializable data class Gapless(val encoderDelay: Int? = null, val encoderPadding: Int? = null, val sampleRate: Int? = null)

@Serializable
data class ReplayGain(val trackGain: Double? = null, val trackPeak: Double? = null, val albumGain: Double? = null, val albumPeak: Double? = null)

@Serializable
data class QueueItem(
    val id: String,
    val title: String,
    val artist: String = "",
    val albumArtist: String = "",
    val artistId: String? = null,
    val album: String = "",
    val albumId: String? = null,
    val disc: Int = 1,
    val track: Int? = null,
    val durationMs: Long? = null,
    val codec: String? = null,
    val art: String? = null,
    val url: String,
    val mime: String = "audio/mpeg",
    val method: String = "direct",
    val continuesToNext: Boolean = false,
    val replayGain: ReplayGain? = null,
    val gapless: Gapless? = null,
)

@Serializable
data class MusicQueue(val items: List<QueueItem> = emptyList(), val index: Int = 0)

@Serializable data class MusicProfile(val audioCodecs: List<String>, val maxBitrateKbps: Int? = null)

@Serializable
data class MusicQueueRequest(
    val albumId: String? = null,
    val artistId: String? = null,
    val trackIds: List<String>? = null,
    val playlistId: String? = null,
    val libraryId: String? = null,
    val shuffle: Boolean? = null,
    val startTrackId: String? = null,
    val limit: Int? = null,
    val profile: MusicProfile? = null,
)

// ---- photos ----

@Serializable
data class PhotoCard(
    val id: String,
    val takenAt: String = "",
    val takenExif: Boolean = true,
    val width: Int? = null,
    val height: Int? = null,
    val folder: String = "",
    val name: String = "",
    val thumb: String = "",
)

@Serializable data class PhotoGps(val latitude: Double, val longitude: Double, val altitude: Double? = null)

@Serializable
data class PhotoDetail(
    val id: String,
    val takenAt: String = "",
    val takenExif: Boolean = true,
    val width: Int? = null,
    val height: Int? = null,
    val folder: String = "",
    val name: String = "",
    val thumb: String = "",
    val path: String? = null,
    val sizeBytes: Long? = null,
    val cameraMake: String? = null,
    val cameraModel: String? = null,
    val lens: String? = null,
    val iso: Int? = null,
    val fNumber: Double? = null,
    val exposure: String? = null,
    val focalLength: Double? = null,
    val gps: PhotoGps? = null,
    val orientation: Int = 1,
    val original: String = "",
    val large: String = "",
)

// ---- books ----

@Serializable
data class BookCard(
    val id: String,
    val kind: String = "ebook", // ebook | comic | audiobook
    val title: String,
    val author: String? = null,
    val series: String? = null,
    val seriesIndex: Double? = null,
    val format: String = "",
    val year: Int? = null,
    val pages: Int? = null,
    val durationMs: Long? = null,
    val art: Art = Art(),
    val meta: String = "",
    val progress: Double? = null,
    val finished: Boolean = false,
)

@Serializable
data class BookChapter(val index: Int = 0, val title: String = "", val startMs: Long = 0, val endMs: Long? = null)

@Serializable
data class BookPart(
    val index: Int = 0,
    val title: String = "",
    val durationMs: Long = 0,
    val startMs: Long = 0,
    val url: String = "",
    val mime: String = "audio/mpeg",
)

@Serializable
data class BookResume(val position: String = "", val percent: Double = 0.0, val finished: Boolean = false, val updatedAt: String = "")

@Serializable
data class BookDetail(
    val id: String,
    val kind: String = "ebook",
    val title: String,
    val author: String? = null,
    val series: String? = null,
    val seriesIndex: Double? = null,
    val format: String = "",
    val year: Int? = null,
    val pages: Int? = null,
    val durationMs: Long? = null,
    val art: Art = Art(),
    val meta: String = "",
    val progress: Double? = null,
    val finished: Boolean = false,
    val description: String? = null,
    @Serializable(with = LenientRichBlocks::class) val descriptionRich: List<RichBlock>? = null,
    val publisher: String? = null,
    val language: String? = null,
    val isbn: String? = null,
    val fileUrl: String? = null,
    val mime: String = "",
    val pagesUrl: String? = null,
    val chapters: List<BookChapter> = emptyList(),
    val parts: List<BookPart> = emptyList(),
    val resume: BookResume? = null,
)

@Serializable data class BookProgressBody(val position: String, val percent: Double, val finished: Boolean? = null)


/** A problem to pick when reporting ("Wrong audio language"), from the server's list. */
@Serializable
data class IssueProblem(val key: String, val kind: String = "other", val label: String = "") {
    /** The heading it is listed under. */
    val heading: String get() = when (kind) { "video" -> "Video"; "audio" -> "Audio"; "subtitle" -> "Subtitles"; else -> "Something else" }
}

@Serializable
data class IssueProblemList(val items: List<IssueProblem> = emptyList())

@Serializable
data class NewIssue(val titleId: String, val problem: String, val message: String? = null)
