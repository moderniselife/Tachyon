package dev.tachyon.android.data

import kotlinx.serialization.Serializable

/** A restart for an update that's about to happen (unix seconds), from `/server/notice`. */
@Serializable
data class ServerNotice(val restartAt: Long? = null)
