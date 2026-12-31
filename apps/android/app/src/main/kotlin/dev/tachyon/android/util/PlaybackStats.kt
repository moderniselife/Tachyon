package dev.tachyon.android.util

import dev.tachyon.android.data.PlaySession
import java.util.Locale

/**
 * The "Stats for nerds" panel in the player: what is playing, how it is delivered and how it is going.
 * Everything here is plain numbers and words; no addresses, tokens or host names ever go in.
 */
object PlaybackStats {
    /** Averages what the player downloaded over the last few seconds (bytes, and how long each piece took). */
    class ThroughputMeter(private val windowMs: Long = 10_000) {
        private class Piece(val at: Long, val bytes: Long, val ms: Long)
        private val pieces = ArrayDeque<Piece>()

        @Synchronized fun add(bytes: Long, loadMs: Long, now: Long) {
            if (bytes <= 0 || loadMs <= 0) return
            pieces.addLast(Piece(now, bytes, loadMs))
            trim(now)
        }

        /** Bits per second while downloading, or null before anything arrived. */
        @Synchronized fun bitsPerSecond(now: Long): Long? {
            trim(now)
            val bytes = pieces.sumOf { it.bytes }
            val ms = pieces.sumOf { it.ms }
            return if (ms > 0) bytes * 8 * 1000 / ms else null
        }

        @Synchronized fun reset() = pieces.clear()
        private fun trim(now: Long) { while (pieces.isNotEmpty() && now - pieces.first().at > windowMs) pieces.removeFirst() }
    }

    /** Counts the times playback ran dry after it had started, and how long each lasted. */
    class StallCounter {
        var count = 0; private set
        private var totalMs = 0L
        private var since: Long? = null

        fun begin(now: Long) { if (since == null) { since = now; count++ } }
        fun end(now: Long) { since?.let { totalMs += now - it; since = null } }
        fun totalAt(now: Long): Long = totalMs + (since?.let { now - it } ?: 0L)
    }

    /** What the player measures live. Each field is null when this player can't tell. */
    data class Live(
        val playerName: String,
        val decoder: String? = null,
        val videoWidth: Int? = null,
        val videoHeight: Int? = null,
        val videoCodec: String? = null,
        val frameRate: Float? = null,
        val hdr: String? = null,
        val audioCodec: String? = null,
        val audioChannels: Int? = null,
        val audioLanguage: String? = null,
        val levelBps: Long? = null,
        val throughputBps: Long? = null,
        val estimateBps: Long? = null,
        val bufferAheadMs: Long = 0,
        val droppedFrames: Int? = null,
        val stalls: Int = 0,
        val stalledMs: Long = 0,
        val lastError: String? = null,
        val subtitle: String? = null,
        val app: String = "",
        val device: String = "",
        val screen: String? = null,
        /** What the display itself is set to (the signal sent to the TV), when Android says. */
        val output: String? = null,
    )

    data class Section(val title: String, val rows: List<Pair<String, String>>)

    /** `12.4 Mbps`, `850 kbps`, or a dash when unknown. */
    fun rate(bps: Long?): String = when {
        bps == null || bps <= 0 -> "–"
        bps >= 1_000_000 -> String.format(Locale.US, "%.1f Mbps", bps / 1_000_000.0)
        else -> "${bps / 1000} kbps"
    }

    /** 1 -> mono, 2 -> stereo, 6 -> 5.1, 8 -> 7.1. */
    fun channels(n: Int): String = when {
        n == 1 -> "mono"
        n == 2 -> "stereo"
        n >= 3 -> "${n - 1}.1"
        else -> "$n ch"
    }

    /** The first characters of a session id: enough to quote in a report, not enough to use. */
    fun shortSession(id: String): String = id.filter { it.isLetterOrDigit() }.take(8)

    /** HDR from Android's colour transfer (6 = PQ, 7 = HLG); null for ordinary video. */
    fun hdrName(colorTransfer: Int?): String? = when (colorTransfer) { 6 -> "HDR10 / PQ"; 7 -> "HLG"; else -> null }

    /** Android's own decoders (`c2.android.*`, `OMX.google.*`) run on the CPU; the rest use the device's video chip. */
    fun decoderKind(name: String?): String? {
        if (name.isNullOrBlank()) return null
        val n = name.lowercase()
        val software = n.startsWith("c2.android.") || n.startsWith("omx.google.") || n.contains("ffmpeg") || n.contains("libgav1") || n.contains("dav1d") || n.contains(".sw.")
        return "$name (${if (software) "software" else "hardware"})"
    }

    /** The sound format from an Android MIME type ("audio/mp4a-latm" -> AAC). */
    fun audioName(mime: String?): String? {
        val sub = mime?.substringAfter('/')?.lowercase()?.takeIf { it.isNotBlank() } ?: return null
        return when {
            sub.startsWith("mp4a") -> "AAC"
            sub == "ac3" || sub == "ac-3" -> "AC3"
            sub == "eac3" || sub == "eac3-joc" -> "E-AC3"
            sub.contains("true-hd") || sub.contains("truehd") -> "TrueHD"
            sub.contains("vnd.dts.hd") -> "DTS-HD"
            sub.contains("vnd.dts") -> "DTS"
            else -> sub.removePrefix("x-").uppercase()
        }
    }

    /** The subtitle format from an Android MIME type; null for the player's own internal cue format. */
    fun subtitleFormat(mime: String?): String? {
        val m = mime?.lowercase() ?: return null
        return when {
            m.contains("media3-cues") || m.contains("exo-cues") -> null
            m.contains("vtt") -> "VTT"
            m.contains("subrip") -> "SRT"
            m.contains("ssa") -> "ASS"
            m.contains("ttml") -> "TTML"
            else -> m.substringAfter('/').removePrefix("x-").uppercase()
        }
    }

    /** Seconds with one decimal, "12.3 s". */
    fun seconds(ms: Long): String = String.format(Locale.US, "%.1f s", ms / 1000.0)

    private fun codec(c: String): String = when (c.lowercase()) {
        "hevc", "h265" -> "HEVC"
        "h264", "avc" -> "H.264"
        else -> c.uppercase()
    }

    fun sections(s: PlaySession, live: Live): List<Section> {
        val t = s.title
        val ver = s.versions.firstOrNull { it.fileId == s.fileId }
        val res = listOfNotNull(live.videoWidth ?: s.video?.width, live.videoHeight ?: s.video?.height).takeIf { it.size == 2 }?.let { "${it[0]}×${it[1]}" }
        val vCodec = live.videoCodec ?: s.video?.codec?.takeIf { it.isNotBlank() }?.let { codec(it) }
        val a = s.tracks.filter { it.type == "audio" }.let { all -> all.firstOrNull { it.default } ?: all.firstOrNull() }
        val ch = live.audioChannels ?: ver?.audioChannels
        val audio = listOfNotNull(
            live.audioCodec ?: a?.codec?.takeIf { it.isNotBlank() }?.let { codec(it) },
            (live.audioLanguage ?: a?.language)?.takeIf { !it.equals("und", true) }?.uppercase(),
            ch?.let { channels(it) }, if (ver?.atmos == true) "Atmos" else null,
        ).joinToString(" · ").ifEmpty { "–" }
        val what = buildList {
            add("Title" to (if (t.isEpisode) listOfNotNull(t.showTitle ?: t.title, t.code).joinToString(" ") else t.title))
            ver?.let { add("Version" to it.label) }
            add("Container" to (s.container.takeIf { it != "other" }?.uppercase() ?: "–"))
            add("Video" to listOfNotNull(vCodec, res).joinToString(" · ").ifEmpty { "–" })
            (live.hdr ?: ver?.hdr?.uppercase())?.let { add("HDR" to it) }
            live.frameRate?.takeIf { it > 0 }?.let { add("Frame rate" to String.format(Locale.US, if (it % 1f < 0.05f) "%.0f fps" else "%.1f fps", it)) }
            s.video?.bitrateKbps?.takeIf { it > 0 }?.let { add("Source bitrate" to rate(it * 1000L)) }
            add("Audio" to audio)
            add("Subtitles" to (live.subtitle ?: "Off"))
        }
        val method = when (s.method) { "remux" -> "Direct stream"; "transcode" -> "Transcode"; else -> "Direct play" + (s.container.takeIf { it != "other" }?.let { " · ${it.uppercase()}" } ?: "") }
        val how = buildList {
            add("Mode" to method)
            s.reasons.forEachIndexed { i, r -> add((if (i == 0) "Why" else "") to r) }
            add("Source" to s.sourceLabel.ifBlank { "–" })
            add("Session" to shortSession(s.id))
        }
        val going = listOf(
            "Network speed" to (live.throughputBps?.let { rate(it) } ?: live.estimateBps?.let { "${rate(it)} (player estimate)" } ?: "–"),
            "Stream needs" to rate(live.levelBps ?: s.video?.bitrateKbps?.let { it * 1000L }),
            "Buffer ahead" to seconds(live.bufferAheadMs),
            "Dropped frames" to (live.droppedFrames?.toString() ?: "–"),
            "Stalls" to (if (live.stalls > 0) "${live.stalls} (${seconds(live.stalledMs)})" else "0"),
            "Last error" to (live.lastError?.takeIf { it.isNotBlank() } ?: "None"),
        )
        val device = buildList {
            add("App" to live.app)
            add("Player" to live.playerName)
            live.decoder?.let { add("Decoder" to it) }
            if (live.device.isNotBlank()) add("Device" to live.device)
            // The app draws at the size of its window (1920×1080 on most TVs, whatever the TV is sent); the output is the TV signal.
            live.output?.let { add("Display output" to it) }
            live.screen?.let { add("App window" to it) }
        }
        return listOf(Section("What is playing", what), Section("How it is delivered", how), Section("How it is going", going), Section("Device", device))
    }

    /** The panel as plain text. */
    fun text(sections: List<Section>): String = sections.joinToString("\n\n") { sec ->
        (listOf(sec.title) + sec.rows.map { (k, v) -> if (k.isEmpty()) "  $v" else "$k: $v" }).joinToString("\n")
    }
}
