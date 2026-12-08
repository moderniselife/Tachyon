package dev.tachyon.android.util

import okhttp3.HttpUrl.Companion.toHttpUrlOrNull

object Urls {
    const val DEFAULT_PORT = 8790

    /** "192.168.1.5" -> "http://192.168.1.5:8790"; keeps an explicit scheme/port; strips trailing slashes and paths. */
    fun normalizeServer(input: String): String? {
        var s = input.trim()
        if (s.isEmpty()) return null
        if (!s.contains("://")) s = "http://$s"
        val parsed = s.toHttpUrlOrNull() ?: return null
        val hasPort = Regex("^[a-z]+://(\\[[^]]+]|[^/:]+):\\d+").containsMatchIn(s.lowercase())
        val host = if (parsed.host.contains(':')) "[${parsed.host}]" else parsed.host
        return when {
            hasPort -> "${parsed.scheme}://$host:${parsed.port}"
            parsed.scheme == "https" -> "https://$host"
            else -> "http://$host:$DEFAULT_PORT"
        }
    }

    /** Resolve an API-relative URL against the server and add token / width. */
    fun media(base: String, url: String?, token: String?, width: Int? = null): String? {
        if (url.isNullOrBlank()) return null
        val abs = if (url.startsWith("http://") || url.startsWith("https://")) url else base.trimEnd('/') + (if (url.startsWith("/")) url else "/$url")
        val parsed = abs.toHttpUrlOrNull() ?: return abs
        val b = parsed.newBuilder()
        if (width != null && parsed.encodedPath.contains("/art/") && parsed.queryParameter("w") == null) b.addQueryParameter("w", width.toString())
        if (!token.isNullOrEmpty() && parsed.queryParameter("token") == null) b.addQueryParameter("token", token)
        return b.build().toString()
    }
}
