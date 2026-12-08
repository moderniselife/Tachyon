package dev.tachyon.android.data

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
    fun build(decoderMimes: Set<String>, maxHeight: Int, hdr: List<String>): DeviceProfile {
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
        )
    }

    fun detect(display: Display?): DeviceProfile {
        val mimes = runCatching {
            MediaCodecList(MediaCodecList.ALL_CODECS).codecInfos
                .filter { !it.isEncoder }
                .flatMap { it.supportedTypes.toList() }
                .toSet()
        }.getOrDefault(emptySet())
        val height = runCatching { display?.mode?.physicalHeight ?: 1080 }.getOrDefault(1080).coerceAtLeast(480)
        val hdr = runCatching {
            display?.hdrCapabilities?.supportedHdrTypes?.toList()?.mapNotNull {
                when (it) {
                    Display.HdrCapabilities.HDR_TYPE_HDR10 -> "hdr10"
                    Display.HdrCapabilities.HDR_TYPE_HLG -> "hlg"
                    Display.HdrCapabilities.HDR_TYPE_DOLBY_VISION -> "dolby-vision"
                    Display.HdrCapabilities.HDR_TYPE_HDR10_PLUS -> "hdr10+"
                    else -> null
                }
            }
        }.getOrNull().orEmpty()
        return build(mimes, height, hdr)
    }
}
