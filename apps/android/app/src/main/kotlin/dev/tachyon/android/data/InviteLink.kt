package dev.tachyon.android.data

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * An invite to a server: `https://<landing>/join#s=<server URL>&c=<code>&n=<server name>` (the link an admin sends),
 * or the `tachyon://join?s=..&c=..&n=..` the landing page opens the app with.
 */
data class InviteLink(val server: String, val code: String, val name: String) {
    /** The server's address to show: host and port only (no scheme, credentials, path or code). */
    val address: String get() = server.substringAfter("://").substringBefore('/').substringBefore('?').substringBefore('#').substringAfterLast('@')

    companion object {
        /** ONE place to change when the landing domain is settled (also the App Link host in AndroidManifest.xml; see landing/README.md). */
        const val LANDING_HOST = "join.tachyon.mojolayers.com"

        fun parse(text: String?): InviteLink? {
            val t = text?.trim().orEmpty()
            val params = when {
                t.startsWith("tachyon://join", ignoreCase = true) -> t.substringAfter('?', "").substringBefore('#')
                t.startsWith("https://$LANDING_HOST/", ignoreCase = true) && t.contains('#') -> t.substringAfter('#')
                else -> return null
            }
            val map = params.split('&').mapNotNull { kv ->
                val i = kv.indexOf('=')
                if (i <= 0) null else kv.substring(0, i) to runCatching { java.net.URLDecoder.decode(kv.substring(i + 1), "UTF-8") }.getOrDefault("")
            }.toMap()
            val server = map["s"].orEmpty().trim().trimEnd('/')
            val code = map["c"].orEmpty().trim().uppercase()
            if (!Regex("^https?://[^\\s/]+.*", RegexOption.IGNORE_CASE).matches(server) || !Regex("^[A-Z0-9]{4,32}$").matches(code)) return null
            return InviteLink(server, code, map["n"].orEmpty().trim().ifBlank { "a Tachyon server" })
        }
    }
}

/** An invite the app was opened with (or the person chose to use from the clipboard), until the Join screen takes it. */
object PendingInvite {
    var invite by mutableStateOf<InviteLink?>(null)
}
