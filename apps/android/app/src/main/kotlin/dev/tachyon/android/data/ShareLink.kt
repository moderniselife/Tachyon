package dev.tachyon.android.data

/** The link the Share button sends: the server's web address plus the page's route, which opens the app on phones and tablets. */
object ShareLink {
    /** `kind` is "title", "album" or "book"; an audiobook's page is the book page. */
    fun url(server: String, kind: String, id: String): String {
        val route = if (kind == "book") "book" else kind
        return server.trim().trimEnd('/') + "/" + route + "/" + java.net.URLEncoder.encode(id, "UTF-8").replace("+", "%20") + "?from=share"
    }

    /** The `s=` address in a `tachyon://` link, tidied for comparing; null when there is none. */
    fun serverOf(link: String): String? {
        val q = link.substringAfter('?', "").substringBefore('#')
        val raw = q.split('&').firstOrNull { it.startsWith("s=") }?.substring(2) ?: return null
        val s = runCatching { java.net.URLDecoder.decode(raw, "UTF-8") }.getOrNull() ?: return null
        return s.trim().trimEnd('/').takeIf { v -> v.startsWith("http://", true) || v.startsWith("https://", true) }
    }

    fun same(a: String?, b: String?): Boolean = a != null && b != null && a.trim().trimEnd('/').equals(b.trim().trimEnd('/'), ignoreCase = true)

    /** Hands the link to the system share sheet. */
    fun share(context: android.content.Context, server: String, kind: String, id: String, name: String) {
        val send = android.content.Intent(android.content.Intent.ACTION_SEND).setType("text/plain")
            .putExtra(android.content.Intent.EXTRA_TEXT, "$name on Tachyon: ${url(server, kind, id)}")
        runCatching { context.startActivity(android.content.Intent.createChooser(send, "Share $name")) }
    }
}
