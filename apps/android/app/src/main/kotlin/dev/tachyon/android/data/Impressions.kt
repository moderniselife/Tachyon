package dev.tachyon.android.data

import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * What the rows showed and what happened (`POST /events/impressions`): each title card at least
 * half on screen, for how long, how long it held focus, where it sat in its row, and whether it
 * was opened. Ranking learns from it on the server: passed over again and again sinks, a long
 * look counts as interest. Gathered here and sent in batches by [AppContainer].
 */
object Impressions {
    private class Item(val titleId: String, val surface: String, var slot: Int, var visibleMs: Long = 0, var focusMs: Long = 0, var opened: Boolean = false)

    private val pending = LinkedHashMap<String, Item>()

    @Synchronized
    fun record(titleId: String, surface: String, slot: Int, visibleMs: Long = 0, focusMs: Long = 0, opened: Boolean = false) {
        if (visibleMs < 1000 && focusMs <= 0 && !opened) return
        val it = pending.getOrPut("$surface|$titleId") { Item(titleId, surface, slot) }
        it.slot = minOf(it.slot, slot)
        it.visibleMs = minOf(60_000, it.visibleMs + visibleMs)
        it.focusMs = minOf(60_000, it.focusMs + focusMs)
        it.opened = it.opened || opened
    }

    /** The batch to send, or null when there is nothing; what it returns is no longer pending. */
    @Synchronized
    fun take(): String? {
        if (pending.isEmpty()) return null
        val items = pending.values.take(300)
        items.forEach { pending.remove("${it.surface}|${it.titleId}") }
        return buildJsonObject {
            put("items", buildJsonArray {
                items.forEach { i ->
                    add(buildJsonObject {
                        put("titleId", i.titleId); put("surface", i.surface); put("slot", i.slot)
                        put("visibleMs", i.visibleMs); put("focusMs", i.focusMs); put("opened", i.opened)
                    })
                }
            })
        }.toString()
    }
}
