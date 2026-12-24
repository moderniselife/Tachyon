package dev.tachyon.android.data

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * A link into the app: `tachyon://party/CODE` (a watch party), `tachyon://live/ID` (a live channel), or one made by a
 * Share button, `tachyon://title/ID?s=<server>` (also `album` and `book`; an audiobook is a book here).
 */
sealed interface DeepLink {
    data class Party(val code: String) : DeepLink
    data class Live(val channelId: String) : DeepLink
    /** A shared film, show, album or book; `server` is the address it lives on (null when the link doesn't say). */
    data class Item(val kind: String, val id: String, val server: String?) : DeepLink

    companion object {
        fun parse(url: String?): DeepLink? {
            val u = url?.trim().orEmpty()
            if (!u.startsWith("tachyon://", ignoreCase = true)) return null
            val rest = u.substring("tachyon://".length)
            val parts = rest.substringBefore('?').substringBefore('#').split('/').filter { it.isNotEmpty() }
            if (parts.size != 2) return null
            val value = runCatching { java.net.URLDecoder.decode(parts[1], "UTF-8") }.getOrNull() ?: return null
            return when (parts[0].lowercase()) {
                "party" -> PartySync.normalise(value).takeIf { it.length == 6 }?.let(::Party)
                "live" -> value.takeIf { it.isNotBlank() }?.let(::Live)
                "title", "album", "book" -> value.takeIf { it.isNotBlank() }?.let { Item(parts[0].lowercase(), it, ShareLink.serverOf(u)) }
                else -> null
            }
        }
    }
}

/** The link the app was opened with, until the signed-in screens pick it up. */
object PendingLink {
    var link by mutableStateOf<DeepLink?>(null)
}
