package dev.tachyon.android.util

import dev.tachyon.android.data.Version

/** Version picker helpers; mirrors web/src/lib/versions.ts. */
object Versions {
    data class Group(val edition: String?, val versions: List<Version>) {
        val name: String get() = editionName(edition)
    }

    /** "4K HDR10 · Remux · Atmos · 58.2 GB" for a picker row. */
    fun text(v: Version): String = "${v.label} · ${bytes(v.size, 1)}"

    /** The version the server plays by default, else the first (they come best first). */
    fun default(versions: List<Version>): Version? = versions.firstOrNull { it.preferred } ?: versions.firstOrNull()

    /** The picked file when it is still one of [versions], else the default one. */
    fun resolve(versions: List<Version>, picked: String?): Version? =
        versions.firstOrNull { it.fileId == picked } ?: default(versions)

    /** Editions present, in order of first appearance (null is the unlabelled cut). */
    fun editions(versions: List<Version>): List<String?> = versions.map { it.edition }.distinct()

    fun editionName(e: String?): String = e ?: "Standard"

    /** Versions grouped by edition, each group best first. */
    fun groupByEdition(versions: List<Version>): List<Group> =
        editions(versions).map { e -> Group(e, versions.filter { it.edition == e }) }

    /** Decimal units like the web app: 58_200_000_000 -> "58.2 GB". */
    fun bytes(n: Long, digits: Int = 2): String {
        if (n <= 0) return "0 B"
        val units = listOf("B", "KB", "MB", "GB", "TB", "PB")
        var v = n.toDouble(); var i = 0
        while (v >= 1000 && i < units.size - 1) { v /= 1000; i++ }
        return if (i == 0) "${v.toLong()} B" else String.format(java.util.Locale.US, "%.${digits}f %s", v, units[i])
    }
}
