package dev.tachyon.android.data

/** AI dubbing: which tracks are dubs, which one a choice means, and what to tell the viewer while it is made. */
object DubLogic {
    const val DUCK = "duck"
    const val VOICE = "voice"

    /** A dub the server offers in the play session (index 5000 and up). */
    fun isDubTrack(t: PlayTrack): Boolean = t.type == "audio" && t.generated == "ai-dub"

    /** The dubs of [session], any language. */
    fun dubTracks(session: PlaySession): List<PlayTrack> = session.tracks.filter(::isDubTrack)

    private fun norm(l: String?): String = l.orEmpty().trim().replace('_', '-').lowercase()

    fun sameLanguage(a: String?, b: String?): Boolean = norm(a).isNotEmpty() && norm(a) == norm(b)

    /** True when the play session already lists a dub into [language] (so choosing it needs no new play session). */
    fun offers(session: PlaySession, language: String): Boolean = dubTracks(session).any { sameLanguage(it.language, language) }

    /**
     * The HLS audio rendition names the server writes: "Arabic (Egyptian) (dub)" (with the original underneath)
     * and "Arabic (Egyptian) (dub, voice only)". Null when [label] is not a dub.
     */
    fun mixOfLabel(label: String?): String? {
        val l = label?.trim() ?: return null
        return when {
            l.endsWith("(dub, voice only)") -> VOICE
            l.endsWith("(dub)") -> DUCK
            else -> null
        }
    }

    /** Is the player's audio track (its HLS label and language) the dub into [language] in [mix]? */
    fun matches(label: String?, trackLanguage: String?, language: String, mix: String): Boolean =
        mixOfLabel(label) == mix && sameLanguage(trackLanguage, language)

    /** One plain sentence for the state of the dub, or null when there is nothing to say. */
    fun line(s: DubStatus?): String? {
        s ?: return null
        return when (s.state) {
            "preparing" -> {
                val eta = s.etaSecs?.takeIf { it > 0 }?.let { Math.round(it).toInt() }
                if (s.leadSecs > 1.0) "Catching up with the dub" else if (eta != null) "Dub starting, about $eta s" else "Dub starting"
            }
            "stopped" -> "Monthly AI limit reached. The original sound is playing."
            "failed" -> (s.error?.takeIf { it.isNotBlank() } ?: "The dub stopped working.") .let { if (it.endsWith(".")) it else "$it." } + " The original sound is playing."
            else -> null
        }
    }

    /** "Dub into..." row text: the language now chosen, else a plain prompt. */
    fun entryLabel(activeName: String?): String = if (activeName != null) "Dub into: $activeName" else "Dub into…"
}
