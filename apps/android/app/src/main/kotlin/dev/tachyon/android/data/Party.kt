package dev.tachyon.android.data

import kotlinx.serialization.Serializable

// Watch together: one movie or episode played in step for everyone in the party.

@Serializable
data class PartyMember(
    val name: String,
    val host: Boolean = false,
    val you: Boolean = false,
    val positionMs: Long? = null,
    val buffering: Boolean = false,
)

@Serializable
data class Party(
    val code: String,
    /** "live": a Live TV party (everyone on the same channel; changing channel moves everyone). */
    val kind: String = "title",
    /** Empty for a Live TV party. */
    val titleId: String,
    /** A Live TV party's channel. */
    val channelId: String? = null,
    val title: String,
    val showTitle: String? = null,
    val playing: Boolean,
    val positionMs: Long,
    /** Where the picture is now, worked out by the server when it answered. */
    val positionNowMs: Long,
    /** Goes up each time someone plays, pauses, seeks or moves to another title. */
    val version: Long,
    val changedBy: String? = null,
    val host: Boolean = false,
    val members: List<PartyMember> = emptyList(),
)

/** What a player in a party should do after hearing from it (the same rules as the web player). */
data class PartyStep(val open: String? = null, val announce: Boolean = false, val seekMs: Long? = null, val play: Boolean? = null)

object PartySync {
    const val JUMP_AFTER_COMMAND_MS = 1000L
    const val JUMP_WHILE_DRIFTING_MS = 3000L

    /**
     * [lastVersion] the version this player last acted on (null: just joined); [partyTitleBefore]
     * the title the party was on when this player last heard from it; [halfTripMs] half the beat's
     * round trip.
     */
    fun step(p: Party, titleId: String, positionMs: Long, paused: Boolean, lastVersion: Long?, partyTitleBefore: String?, halfTripMs: Long = 0): PartyStep {
        if (p.titleId != titleId) {
            if (partyTitleBefore == p.titleId && lastVersion == p.version) return PartyStep(announce = true)
            return PartyStep(open = p.titleId)
        }
        val target = p.positionNowMs + if (p.playing) halfTripMs else 0
        val drift = kotlin.math.abs(positionMs - target)
        val fresh = lastVersion == null || p.version != lastVersion
        val seek = if (if (fresh) drift > JUMP_AFTER_COMMAND_MS else p.playing && drift > JUMP_WHILE_DRIFTING_MS) target else null
        val play = if (paused == p.playing) p.playing else null
        return PartyStep(seekMs = seek, play = play)
    }

    /** The code as typed or read out: letters and digits, upper case. */
    fun normalise(code: String): String = code.filter { it.isLetterOrDigit() }.uppercase()
}
