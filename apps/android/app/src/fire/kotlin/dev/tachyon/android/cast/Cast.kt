package dev.tachyon.android.cast

import android.content.Context
import dev.tachyon.android.data.CastLogic

// Fire TV build: Fire OS has no Google Play services, so there is no Google Cast sender. The TV
// app never shows the cast button anyway; this keeps the shared player code the same everywhere.

data class CastRoute(val id: String, val name: String)

@Suppress("UNUSED_PARAMETER", "unused")
class CastController(private val appContext: Context) {
    val available: Boolean = false
    val connected: Boolean = false
    val deviceName: String? = null
    val deviceModel: String? = null
    val routes: List<CastRoute> = emptyList()
    val playing: Boolean = false
    val position: Long = 0L
    val ended: Boolean = false

    fun start() {}
    fun stop(endSession: Boolean = false) {}
    fun selectRoute(id: String) {}
    fun disconnect() {}
    fun load(
        source: CastLogic.Source, tracks: List<CastLogic.TextTrack>, activeTrackIds: List<Int>,
        title: String, subtitle: String?, image: String?, startMs: Long,
    ): Boolean = false
    fun togglePlay() {}
    fun seek(ms: Long) {}
    fun setActiveTracks(ids: List<Int>) {}
}
