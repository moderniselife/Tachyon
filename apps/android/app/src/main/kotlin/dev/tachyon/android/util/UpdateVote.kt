package dev.tachyon.android.util

import dev.tachyon.android.data.UpdateChoice
import dev.tachyon.android.data.UpdateNotice
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

/** The words of the update vote in the "restart coming" banner (same wording as the web app). */
object UpdateVote {
    /** A clock time in the viewer's own zone: "3:00 AM". */
    fun clock(atSecs: Long, zone: ZoneId = ZoneId.systemDefault(), locale: Locale = Locale.getDefault()): String =
        DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(locale).withZone(zone).format(Instant.ofEpochSecond(atSecs))
            .replace(' ', ' ')

    /** What a choice says on its button; tonight and tomorrow carry the viewer's own clock time (the server's 3 am is in the admin's zone). */
    fun choiceText(c: UpdateChoice, zone: ZoneId = ZoneId.systemDefault(), locale: Locale = Locale.getDefault()): String = when (c.id) {
        "night" -> "Tonight · ${clock(c.at, zone, locale)}"
        "tomorrow" -> "Tomorrow · ${clock(c.at, zone, locale)}"
        else -> c.label
    }

    /** The button with the number of votes after it, when there are any. */
    fun buttonText(c: UpdateChoice, zone: ZoneId = ZoneId.systemDefault(), locale: Locale = Locale.getDefault()): String =
        choiceText(c, zone, locale) + if (c.votes > 0) " · ${c.votes}" else ""

    /** The line above the choices, or instead of them once decided (or urgent). */
    fun line(u: UpdateNotice, nowSecs: Long, zone: ZoneId = ZoneId.systemDefault(), locale: Locale = Locale.getDefault()): String {
        if (u.state == "urgent") {
            val left = maxOf(0L, (u.installAt ?: nowSecs) - nowSecs)
            return if (left > 0) "An urgent fix is going in, in ${if (left < 90) "$left s" else "${Math.round(left / 60.0)} minutes"}. You'll carry on right where you are."
            else "An urgent fix is going in. You'll carry on right where you are."
        }
        val at = u.installAt
        if (u.state == "decided" && at != null) return "The update goes in at ${clock(at, zone, locale)}, or earlier if nobody is watching. You'll get a 30 second warning."
        val mins = maxOf(0L, Math.ceil((u.closesAt - nowSecs) / 60.0).toLong())
        return "A server update is waiting. When should it go in? Voting closes in $mins min."
    }

    /** Whether there is anything to vote on right now. */
    fun canVote(u: UpdateNotice?, nowSecs: Long): Boolean = u != null && u.state == "voting" && nowSecs < u.closesAt && u.choices.isNotEmpty()

    /** The choice to show as picked: our own vote when it is still one of the choices, else the decided one. */
    fun selected(u: UpdateNotice, myVote: String?): String? = myVote?.takeIf { v -> u.choices.any { it.id == v } } ?: u.decided
}
