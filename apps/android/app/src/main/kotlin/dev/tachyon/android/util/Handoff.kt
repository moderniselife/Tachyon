package dev.tachyon.android.util

import java.net.URLEncoder

/**
 * Builds the web reader URL that carries a session in the fragment: `<server>/read/{id}#handoff=<token>&profile=<id>`.
 * The fragment never reaches the server or its logs. Parsed by web/src/lib/handoff.ts.
 */
object Handoff {
    fun readerUrl(base: String, bookId: String, token: String?, profileId: String?): String {
        val root = base.trimEnd('/') + "/read/" + enc(bookId)
        if (token.isNullOrBlank()) return root
        val frag = buildString {
            append("handoff=").append(enc(token))
            if (!profileId.isNullOrBlank()) append("&profile=").append(enc(profileId))
        }
        return "$root#$frag"
    }

    private fun enc(s: String) = URLEncoder.encode(s, "UTF-8").replace("+", "%20").replace("%7E", "~")
}
