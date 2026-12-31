package dev.tachyon.android.data

import android.content.Context
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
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

    /**
     * The profile to send: surround kept as it is when [keep] is true, else stereo (the server mixes surround down, voices
     * at full level). [keep] is the person's choice in Settings, or when they have not chosen, [surroundOutput].
     */
    fun withSurround(p: DeviceProfile, keep: Boolean): DeviceProfile = p.copy(maxAudioChannels = if (keep) null else 2)

    /** One audio output the device reports: its [type] (an AudioDeviceInfo.TYPE_*), its largest channel count and its encodings (AudioFormat.ENCODING_*). */
    data class AudioOut(val type: Int, val maxChannels: Int, val encodings: Set<Int>)

    private val hdmiTypes = setOf(AudioDeviceInfo.TYPE_HDMI, AudioDeviceInfo.TYPE_HDMI_ARC, 29 /* TYPE_HDMI_EARC, API 34 */)

    /** Surround formats a TV or receiver can be sent as they are (Dolby Digital and Plus, Atmos, DTS, TrueHD). */
    private val surroundEncodings = setOf(
        AudioFormat.ENCODING_AC3, AudioFormat.ENCODING_E_AC3, AudioFormat.ENCODING_E_AC3_JOC,
        AudioFormat.ENCODING_DTS, AudioFormat.ENCODING_DTS_HD, AudioFormat.ENCODING_DOLBY_TRUEHD,
    )

    /**
     * True when the current output is an HDMI, ARC or eARC link whose other end says it takes more than two channels:
     * either multichannel PCM or a surround format. Anything else (the phone's speaker, headphones, Bluetooth, a USB
     * headset, nothing reported) is stereo. Pure so it can be unit-tested.
     */
    fun surroundOutput(outs: List<AudioOut>): Boolean =
        outs.any { it.type in hdmiTypes && (it.maxChannels > 2 || it.encodings.any { e -> e in surroundEncodings }) }

    /** Reads the outputs the device has right now; called at every play so a changed output is noticed. False when unsure. */
    fun surroundOutput(context: Context): Boolean = runCatching {
        val am = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
        surroundOutput(am.getDevices(AudioManager.GET_DEVICES_OUTPUTS).map { d ->
            AudioOut(d.type, d.channelCounts.maxOrNull() ?: 0, d.encodings.toSet())
        })
    }.getOrDefault(false)

    /** Settings: [setting] null = Automatic (what the output can do), true = On, false = Off. */
    fun keepSurround(setting: Boolean?, surroundOutput: Boolean): Boolean = setting ?: surroundOutput

    /** What the Settings row says, the same words in every app. */
    fun surroundNote(setting: Boolean?, surroundOutput: Boolean): String = when {
        setting == true -> "On: surround sound is sent as it is. Use this with a receiver or soundbar."
        setting == false -> "Off: surround sound is mixed down to stereo, so voices are not quiet on TV speakers."
        surroundOutput -> "Automatic (surround): your TV or receiver supports it, so surround sound is sent as it is."
        else -> "Automatic (stereo): surround sound is mixed down to stereo, so voices are not quiet on speakers or headphones."
    }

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
