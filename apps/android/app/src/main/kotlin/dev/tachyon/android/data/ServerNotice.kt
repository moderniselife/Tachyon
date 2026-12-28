package dev.tachyon.android.data

import kotlinx.serialization.Serializable

/** What `/server/notice` says: a restart for an update that's about to happen (unix seconds), and,
 *  from a server with update votes, the vote itself. An older server sends no [update]. */
@Serializable
data class ServerNotice(val restartAt: Long? = null, val update: UpdateNotice? = null)

/** An update that waits for a decision (state `voting`), has one (`decided`) or goes in soon (`urgent`). */
@Serializable
data class UpdateNotice(
    val state: String = "voting",
    val closesAt: Long = 0,
    val installAt: Long? = null,
    val summary: List<String> = emptyList(),
    val choices: List<UpdateChoice> = emptyList(),
    val decided: String? = null,
)

/** One answer to "when should it go in?": [at] is when it would install if decided now (unix seconds). */
@Serializable
data class UpdateChoice(val id: String, val label: String = "", val at: Long = 0, val votes: Int = 0)

/** `GET /update/poll` and `POST /update/vote`: the vote, and what this account chose. */
@Serializable
data class UpdatePoll(val update: UpdateNotice? = null, val myVote: String? = null)
