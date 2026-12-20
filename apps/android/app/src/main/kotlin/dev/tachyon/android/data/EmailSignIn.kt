package dev.tachyon.android.data

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.serialization.Serializable

/** `GET /auth/email`: does this server offer "Email me a sign-in link"? */
@Serializable
data class EmailStatus(val enabled: Boolean = false, val relayUrl: String? = null)

/** `GET /me/email`: this account's email (see Settings > Email). */
@Serializable
data class MyEmail(val email: String? = null, val confirmed: Boolean = false, val pending: String? = null, val signInEnabled: Boolean = false)

/** The sign-in relay's page for a TV: a phone types an email there. The code is after the #, which no server is sent. */
fun relayTvLink(relayUrl: String, code: String): String = relayUrl.trimEnd('/') + "/tv#c=" + PairLink.normalise(code)

/** The same answer to every ask, whether or not the address has an account. */
@Serializable
data class EmailLinkReply(val ok: Boolean = true, val message: String = "")

/**
 * A sign-in link opened in the app: `tachyon://signin?s=<server URL>&t=<token>` (the web page behind the link in the email
 * has an "Open the Tachyon app instead" button that makes it).
 */
data class EmailSignInLink(val server: String, val token: String) {
    companion object {
        fun parse(text: String?): EmailSignInLink? {
            val t = text?.trim().orEmpty()
            if (!t.startsWith("tachyon://signin", ignoreCase = true)) return null
            val map = t.substringAfter('?', "").substringBefore('#').split('&').mapNotNull { kv ->
                val i = kv.indexOf('=')
                if (i <= 0) null else kv.substring(0, i) to runCatching { java.net.URLDecoder.decode(kv.substring(i + 1), "UTF-8") }.getOrDefault("")
            }.toMap()
            val server = map["s"].orEmpty().trim().trimEnd('/')
            val token = map["t"].orEmpty().trim()
            if (!Regex("^https?://[^\\s/]+.*", RegexOption.IGNORE_CASE).matches(server)) return null
            if (!Regex("^[A-Za-z0-9]{16,128}$").matches(token)) return null
            return EmailSignInLink(server, token)
        }
    }
}

/** A sign-in link the app was opened with, until it has been used. */
object PendingEmailSignIn {
    var link by mutableStateOf<EmailSignInLink?>(null)
}
