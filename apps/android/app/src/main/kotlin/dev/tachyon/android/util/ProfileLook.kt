package dev.tachyon.android.util

/** The colours and icons a profile can pick: the same fixed sets the server accepts. */
object ProfileLook {
    val colors = listOf("#7C9CFF", "#5EEAD4", "#F0B35A", "#F472B6", "#A78BFA", "#F87171", "#4ADE80", "#38BDF8")
    val icons = listOf(
        "\uD83E\uDD8A" to "Fox", "\uD83D\uDC3C" to "Panda", "\uD83D\uDE80" to "Rocket", "\uD83C\uDF19" to "Moon",
        "\uD83D\uDD25" to "Fire", "\uD83C\uDF3F" to "Herb", "\u2B50" to "Star", "\uD83C\uDFA7" to "Headphones",
    )

    /** What goes in a profile's circle: its icon, else the first letter of its name. */
    fun mark(name: String, icon: String?): String = icon?.takeIf { it.isNotEmpty() } ?: name.take(1).uppercase()
}
