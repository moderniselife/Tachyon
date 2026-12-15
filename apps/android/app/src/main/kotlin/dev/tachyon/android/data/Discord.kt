package dev.tachyon.android.data

import kotlinx.serialization.Serializable

/** Settings > Discord: whether this account is linked to a Discord account, so the Tachyon helper
 *  on Discord can look up its devices, plays and reports when asked for help. */
@Serializable
data class DiscordStatus(
    val linked: Boolean = false,
    val discordId: String? = null,
    val linkedAt: String? = null,
    /** What to do with a code (the admin can word it; `CODE` stands for the code). */
    val hint: String = "",
)

/** A code to send to the helper; it works for ten minutes. */
@Serializable
data class DiscordCode(val code: String, val expiresAt: String, val hint: String = "")
