package dev.tachyon.android.util

/**
 * Where a picture that fills its box (ContentScale.Crop) should sit so a point on it, the server's
 * backdrop focus (faces, else the busiest part), stays in view: a tall box crops the sides of a
 * wide picture, a wide box its top and bottom.
 */
object CropFocus {
    /** One axis: 0..1 (0 = picture's start edge at the box's, 1 = end edge) that centres [focus]
     *  in the window showing [visible] (0..1) of the picture, as far as the edges allow. */
    private fun axis(focus: Float, visible: Float): Float {
        if (visible >= 1f) return 0.5f
        val offset = (focus - visible / 2f).coerceIn(0f, 1f - visible)
        return offset / (1f - visible)
    }

    /**
     * The (horizontal, vertical) position, each 0..1 (0.5 = centred), for a picture of
     * [imageAspect] (width / height) cropped into a box of [boxAspect]. Unknown sizes: centred.
     */
    fun position(focusX: Float, focusY: Float, imageAspect: Float, boxAspect: Float): Pair<Float, Float> {
        if (!(imageAspect > 0f) || !(boxAspect > 0f)) return 0.5f to 0.5f
        val fx = focusX.coerceIn(0f, 1f)
        val fy = focusY.coerceIn(0f, 1f)
        return if (boxAspect < imageAspect) axis(fx, boxAspect / imageAspect) to 0.5f
        else 0.5f to axis(fy, imageAspect / boxAspect)
    }

    /** The same as a Compose alignment bias (-1 start edge, 0 centre, 1 end edge). */
    fun bias(position: Float): Float = position * 2f - 1f
}
