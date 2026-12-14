package dev.tachyon.android.data

import kotlinx.serialization.Serializable

// YouTube through Tachyon: the server finds the videos (yt-dlp) and plays them as HLS. A profile
// signs in with cookies exported from a browser, or uses the account the admin set for everyone.

@Serializable
data class YouTubeStatus(
    val enabled: Boolean = false,
    val available: Boolean = false,
    val restricted: Boolean = false,
    val signedIn: Boolean = false,
    /** `profile`, `server` or null. */
    val account: String? = null,
    val needsSignIn: Boolean = false,
    val markWatched: Boolean = false,
    val error: String? = null,
) {
    /** Shown in the navigation: on for this server and this profile. */
    val visible get() = enabled && !restricted
}

@Serializable
data class YouTubeItem(
    val id: String,
    val title: String = "",
    val channel: String? = null,
    val channelId: String? = null,
    val duration: Double? = null,
    val thumbnail: String = "",
    val viewCount: Long? = null,
    val timestamp: Long? = null,
    val live: Boolean = false,
    val positionS: Double? = null,
    val finished: Boolean = false,
) {
    val progress: Float get() = when {
        finished -> 1f
        positionS != null && duration != null && duration > 0 -> (positionS / duration).toFloat().coerceIn(0f, 1f)
        else -> 0f
    }
    val thumb get() = thumbnail.ifBlank { "https://i.ytimg.com/vi/$id/mqdefault.jpg" }
    val meta get() = listOfNotNull(channel, YouTubeFormat.views(viewCount), YouTubeFormat.ago(timestamp)).filter { it.isNotBlank() }.joinToString(" · ")
}

@Serializable
data class YouTubeSection(val items: List<YouTubeItem> = emptyList(), val error: String? = null, val code: String? = null)

@Serializable
data class YouTubeHome(
    val `continue`: List<YouTubeItem> = emptyList(),
    val subscriptions: YouTubeSection = YouTubeSection(),
    val recommended: YouTubeSection = YouTubeSection(),
    val account: String? = null,
)

@Serializable
data class YouTubeList(val items: List<YouTubeItem> = emptyList())

@Serializable
data class YouTubeChannel(val id: String, val name: String = "", val avatar: String? = null, val banner: String? = null, val subscribers: Long? = null)

@Serializable
data class YouTubeChannelPage(val channel: YouTubeChannel? = null, val title: String? = null, val items: List<YouTubeItem> = emptyList())

@Serializable
data class YouTubeVideo(
    val id: String,
    val title: String = "",
    val channel: String? = null,
    val channelId: String? = null,
    val duration: Double? = null,
    val description: String? = null,
    val viewCount: Long? = null,
    val uploadDate: String? = null,
    val live: Boolean = false,
)

@Serializable
data class YouTubePlay(
    val id: String,
    val hlsUrl: String,
    val live: Boolean = false,
    val startMs: Long = 0,
    val durationMs: Long? = null,
    val video: YouTubeVideo,
)

enum class YouTubeFeed(val path: String, val label: String) {
    Subscriptions("subscriptions", "Subscriptions"),
    WatchLater("watch-later", "Watch later"),
    Liked("liked", "Liked"),
    History("history", "History"),
}

object YouTubeFormat {
    fun duration(s: Double?): String? {
        if (s == null || s <= 0) return null
        val t = Math.round(s).toInt()
        val h = t / 3600
        val m = (t % 3600) / 60
        val sec = t % 60
        return if (h > 0) "%d:%02d:%02d".format(h, m, sec) else "%d:%02d".format(m, sec)
    }

    fun views(n: Long?): String? {
        if (n == null) return null
        fun short(v: Double, unit: String) = if (v >= 10) "${v.toLong()}$unit views" else "%.1f$unit views".format(v)
        return when {
            n >= 1_000_000_000 -> short(n / 1e9, "B")
            n >= 1_000_000 -> short(n / 1e6, "M")
            n >= 1_000 -> short(n / 1e3, "K")
            n == 1L -> "1 view"
            else -> "$n views"
        }
    }

    fun ago(ts: Long?, nowMs: Long = System.currentTimeMillis()): String? {
        if (ts == null) return null
        val d = maxOf(0L, nowMs / 1000 - ts)
        fun unit(n: Long, w: String) = "$n $w${if (n == 1L) "" else "s"} ago"
        return when {
            d < 3600 -> unit(maxOf(1, d / 60), "minute")
            d < 86400 -> unit(d / 3600, "hour")
            d < 86400L * 30 -> unit(d / 86400, "day")
            d < 86400L * 365 -> unit(d / (86400L * 30), "month")
            else -> unit(d / (86400L * 365), "year")
        }
    }
}
