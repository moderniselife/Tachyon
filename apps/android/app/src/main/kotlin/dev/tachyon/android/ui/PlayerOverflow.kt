package dev.tachyon.android.ui

/**
 * The player's row of option chips (Audio, Subtitles, ...) on a narrow screen: how many fit in one line, and how tall the
 * "Stats for nerds" panel may be. Pure numbers (in dp) so they can be tested without a screen.
 */
internal object PlayerOverflow {
    /** Below this width (a phone in portrait) the chips sit on their own line and the ones that don't fit go behind "More". */
    const val NARROW_DP = 600f
    /** Room kept for the back button and title on the same line as the chips. */
    const val TITLE_RESERVE_DP = 340f
    const val CHIP_GAP_DP = 4f
    /** The capsule's own padding on both sides. */
    const val CAPSULE_PAD_DP = 12f

    /** About how wide a chip is: 14sp medium text plus 14dp padding either side. */
    fun chipWidth(label: String): Float = 28f + label.length * 7.6f

    val moreWidth: Float = chipWidth("More")

    /** How many of the chips (in order) show in one line of [availableDp]; the rest go behind "More". All of them when they fit. */
    fun visibleCount(widths: List<Float>, availableDp: Float): Int {
        val room = availableDp - CAPSULE_PAD_DP
        fun need(n: Int) = widths.take(n).sum() + CHIP_GAP_DP * (n - 1).coerceAtLeast(0)
        if (need(widths.size) <= room) return widths.size
        var n = widths.size - 1
        while (n > 0 && need(n) + CHIP_GAP_DP + moreWidth > room) n--
        return n
    }

    /** Space kept between the title card and the chips. */
    const val TITLE_GAP_DP = 16f

    /**
     * Width the chips may use in the top line: the screen less both gutters and, beside the title card, the card's own
     * width (measured; [TITLE_RESERVE_DP] until it has been) and a gap. A long title makes the card wider, so fewer chips fit.
     */
    fun chipsRoom(screenDp: Float, gutterDp: Float, narrow: Boolean, titleCardDp: Float?): Float {
        val beside = if (narrow) 0f else (titleCardDp ?: TITLE_RESERVE_DP) + gutterDp + TITLE_GAP_DP
        return screenDp - 2 * gutterDp - beside
    }

    /** The tallest the stats panel may be: the screen less the system bars and the margin around the panel. */
    fun statsMaxHeight(availableDp: Float, marginDp: Float = 24f): Float = (availableDp - 2 * marginDp).coerceAtLeast(160f)
}
