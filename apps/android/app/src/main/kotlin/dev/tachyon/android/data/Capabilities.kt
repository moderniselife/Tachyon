package dev.tachyon.android.data

import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.view.Display

/** Builds the capability profile sent with POST /titles/{id}/play. */
object Capabilities {
    private val videoMimes = linkedMapOf(
        "video/avc" to "h264",
        "video/hevc" to "hevc",
        "video/x-vnd.on2.vp9" to "vp9",
        "video/av01" to "av1",
        "video/mpeg2" to "mpeg2",
        "video/x-vnd.on2.vp8" to "vp8",
    )
    private val audioMimes = linkedMapOf(
        "audio/mp4a-latm" to "aac",
        "audio/ac3" to "ac3",
        "audio/eac3" to "eac3",
        "audio/eac3-joc" to "eac3",
        "audio/opus" to "opus",
        "audio/vorbis" to "vorbis",
        "audio/flac" to "flac",
        "audio/mpeg" to "mp3",
        "audio/true-hd" to "truehd",
        "audio/vnd.dts" to "dts",
        "audio/vnd.dts.hd" to "dts-hd",
        "audio/raw" to "pcm",
    )

    /** Pure so it can be unit-tested: [decoderMimes] are the MIME types the device can decode. */
    fun build(decoderMimes: Set<String>, maxHeight: Int, hdr: Boolean, h264High10: Boolean = false): DeviceProfile {
        val lower = decoderMimes.map { it.lowercase() }.toSet()
        // H.264 + AAC are mandatory on every Android device even if enumeration comes back empty.
        val video = (videoMimes.filterKeys { it in lower }.values.toSet() + "h264").toList()
        val audio = (audioMimes.filterKeys { it in lower }.values.toSet() + "aac" + "mp3" + "pcm").toList()
        return DeviceProfile(
            containers = listOf("mkv", "mp4", "webm", "ts"),
            videoCodecs = video,
            audioCodecs = audio,
            maxHeight = maxHeight,
            hdr = hdr,
            subtitles = listOf("srt", "ass", "vtt", "pgs"),
            hls = true,
            hardwareH264Only = !h264High10,
        )
    }

    /** The profile to send: stereo (the server mixes surround down, voices at full level) unless the person keeps surround. */
    fun withSurround(p: DeviceProfile, keep: Boolean): DeviceProfile = p.copy(maxAudioChannels = if (keep) null else 2)

    private fun decodesHigh10(infos: List<MediaCodecInfo>): Boolean = runCatching {
        infos.any { c ->
            c.supportedTypes.any { it.equals("video/avc", ignoreCase = true) } &&
                c.getCapabilitiesForType("video/avc").profileLevels.any { it.profile == MediaCodecInfo.CodecProfileLevel.AVCProfileHigh10 }
        }
    }.getOrDefault(false)

    /** Asks the device's codec list once (slow on a weak TV: 100s of ms), so call it off the main thread. */
    fun detect(display: Display?): DeviceProfile {
        val decoders = runCatching { MediaCodecList(MediaCodecList.ALL_CODECS).codecInfos.filter { !it.isEncoder } }.getOrDefault(emptyList())
        val mimes = decoders.flatMap { it.supportedTypes.toList() }.toSet()
        val height = runCatching { display?.mode?.physicalHeight ?: 1080 }.getOrDefault(1080).coerceAtLeast(480)
        val hdr = runCatching { display?.hdrCapabilities?.supportedHdrTypes?.isNotEmpty() == true }.getOrDefault(false)
        return build(mimes, height, hdr, decodesHigh10(decoders))
    }
}

/**
 * The note over a video that just started: what the server skipped to get here, and what it converts and why. The same
 * conversion is told once, not again at every episode or after every change of track.
 */
class StartNotes {
    private var told: String? = null

    fun text(episode: String?, conversion: String?): String? {
        val c = conversion?.takeIf { it.isNotBlank() && it != told }
        if (c != null) told = c
        return listOfNotNull(episode?.takeIf { it.isNotBlank() }, c).joinToString(" ").ifEmpty { null }
    }
}
