package dev.tachyon.android.data

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.serialization.Serializable

/** The TV asked for a sign-in code (`POST /auth/pair/start`); the secret stays on the TV. */
@Serializable
data class PairStart(val code: String, val secret: String, val expiresIn: Int = 600)

/** The TV asking whether a phone said yes: `pending`, or once `approved` with the sign-in made for the TV. */
@Serializable
data class PairPoll(val status: String = "pending", val login: LoginResponse? = null)

/** The phone asking who is behind a code. */
@Serializable
data class PairInfo(val valid: Boolean = false, val device: String = "")

@Serializable
data class PairApproved(val ok: Boolean = false, val device: String = "")

/**
 * What a TV's sign-in QR code holds, `tachyon://pair?s=<server URL>&c=<code>` (or the web app's `<server>/pair?c=<code>`),
 * or a code typed by hand (no server then).
 */
data class PairLink(val code: String, val server: String?) {
    /** True when the link is for [here] (or names no server). */
    fun isFor(here: String?): Boolean =
        server == null || here == null || server.trimEnd('/').equals(here.trimEnd('/'), ignoreCase = true)

    companion object {
        private val CODE = Regex("^[ABCDEFGHJKMNPQRSTUVWXYZ23456789]{6}$")

        /** Letters and digits only, upper case: "ab2-c3d" is "AB2C3D". */
        fun normalise(text: String): String = text.filter { it.code < 128 && it.isLetterOrDigit() }.uppercase()

        fun isCode(text: String): Boolean = CODE.matches(normalise(text))

        fun link(server: String, code: String): String =
            "tachyon://pair?s=${java.net.URLEncoder.encode(server, "UTF-8")}&c=$code"

        fun parse(text: String?): PairLink? {
            val t = text?.trim().orEmpty()
            if (t.isEmpty()) return null
            if (isCode(t)) return PairLink(normalise(t), null)
            val (params, origin) = when {
                t.startsWith("tachyon://pair", ignoreCase = true) -> t.substringAfter('?', "").substringBefore('#') to null
                (t.startsWith("http://", true) || t.startsWith("https://", true)) &&
                    t.substringBefore('?').trimEnd('/').substringAfter("://").substringAfter('/', "").equals("pair", true) ->
                    t.substringAfter('?', "").substringBefore('#') to t.substringBefore("://") + "://" + t.substringAfter("://").substringBefore('/')
                else -> return null
            }
            val map = params.split('&').mapNotNull { kv ->
                val i = kv.indexOf('=')
                if (i <= 0) null else kv.substring(0, i) to runCatching { java.net.URLDecoder.decode(kv.substring(i + 1), "UTF-8") }.getOrDefault("")
            }.toMap()
            val code = normalise(map["c"].orEmpty())
            if (!CODE.matches(code)) return null
            // a server that is not http(s) is dropped, not trusted
            val server = (origin ?: map["s"]).orEmpty().trim().trimEnd('/').takeIf { Regex("^https?://[^\\s/]+.*", RegexOption.IGNORE_CASE).matches(it) }
            return PairLink(code, server)
        }
    }
}

/** A TV code the app was opened with (the phone's camera read the QR code), until the signed-in screens ask about it. */
object PendingPair {
    var link by mutableStateOf<PairLink?>(null)
}
