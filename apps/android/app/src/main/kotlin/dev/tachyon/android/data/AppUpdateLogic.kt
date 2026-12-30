package dev.tachyon.android.data

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/**
 * Where the app looks for new versions. The ONE place to change when updates move from the rolling
 * "nightly" release to the main release: point [RELEASE_URL] at the new release and, if its file
 * names differ, adjust the names in [AppUpdateLogic.chooseAsset] and [AppUpdateLogic.latestBuild].
 */
object UpdateSource {
    const val RELEASE_URL = "https://api.github.com/repos/moderniselife/Tachyon/releases/tags/nightly"
    /** The most often the app asks GitHub (its anonymous limit is 60 requests an hour per address). */
    const val CHECK_EVERY_MS = 6L * 60 * 60 * 1000
    /** Files are only fetched from this project's releases (the release answer is not trusted blindly). */
    private const val DOWNLOAD_PREFIX = "https://github.com/moderniselife/Tachyon/releases/download/"
    fun trusts(url: String) = url.startsWith(DOWNLOAD_PREFIX)
}

@Serializable
data class ReleaseAsset(
    val name: String = "",
    val size: Long = 0,
    /** "sha256:<hex>", published by GitHub for every asset. */
    val digest: String? = null,
    val browser_download_url: String = "",
)

@Serializable
data class ReleaseInfo(val assets: List<ReleaseAsset> = emptyList())

/** What [AppUpdateLogic.parseRelease] makes of GitHub's answer. */
sealed interface ReleaseParse {
    data class Ok(val release: ReleaseInfo) : ReleaseParse
    /** GitHub said "too many requests" (HTTP 403 or 429): try again later, say nothing. */
    data object RateLimited : ReleaseParse
    /** Not a release we can read. */
    data object Unreadable : ReleaseParse
}

/** A build that can be installed: its number, the file, and the checksum to check it against. */
data class UpdateOffer(val build: Int, val asset: ReleaseAsset) {
    val sha256: String? get() = asset.digest?.removePrefix("sha256:")?.takeIf { asset.digest.startsWith("sha256:") && it.length == 64 }?.lowercase()
}

object AppUpdateLogic {
    private val androidName = Regex("""^Tachyon-Android-0\.1\.(\d+)\.apk$""")
    private val androidTvName = Regex("""^Tachyon-AndroidTV-0\.1\.(\d+)\.apk$""")
    const val FIRE_TV_NAME = "Tachyon-FireTV.apk"

    /** The build number in "0.1.272" or "0.1.272-firetv"; null when it isn't one of ours. */
    fun buildOf(versionName: String?): Int? = versionName?.let { Regex("""^0\.1\.(\d+)""").find(it)?.groupValues?.get(1)?.toIntOrNull() }

    fun isNewer(latest: Int?, running: Int): Boolean = latest != null && latest > running

    fun parseRelease(status: Int, body: String?): ReleaseParse {
        if (status == 429 || status == 403) return ReleaseParse.RateLimited
        if (status !in 200..299 || body.isNullOrBlank()) return ReleaseParse.Unreadable
        return runCatching { ReleaseParse.Ok(Json { ignoreUnknownKeys = true; coerceInputValues = true }.decodeFromString(ReleaseInfo.serializer(), body)) }
            .getOrDefault(ReleaseParse.Unreadable)
    }

    /**
     * The newest build number on the release. Fire TV's file has no number in its name, but it is built in the
     * same run as the phone and Android TV files, so their number is its number.
     */
    fun latestBuild(release: ReleaseInfo): Int? =
        release.assets.mapNotNull { a -> (androidName.find(a.name) ?: androidTvName.find(a.name))?.groupValues?.get(1)?.toIntOrNull() }.maxOrNull()

    /** The file for this device: Fire TV, Android TV or Google TV, or a phone or tablet. Null when the release has none. */
    fun chooseAsset(release: ReleaseInfo, fireTv: Boolean, tv: Boolean): UpdateOffer? {
        val build = latestBuild(release) ?: return null
        val asset = when {
            fireTv -> release.assets.firstOrNull { it.name == FIRE_TV_NAME }
            tv -> release.assets.firstOrNull { androidTvName.find(it.name)?.groupValues?.get(1)?.toIntOrNull() == build }
            else -> release.assets.firstOrNull { androidName.find(it.name)?.groupValues?.get(1)?.toIntOrNull() == build }
        } ?: return null
        if (!UpdateSource.trusts(asset.browser_download_url)) return null
        return UpdateOffer(build, asset)
    }

    /** The offer when it is newer than the running build, else null. */
    fun newerOffer(release: ReleaseInfo, fireTv: Boolean, tv: Boolean, running: Int): UpdateOffer? =
        chooseAsset(release, fireTv, tv)?.takeIf { isNewer(it.build, running) }
}
