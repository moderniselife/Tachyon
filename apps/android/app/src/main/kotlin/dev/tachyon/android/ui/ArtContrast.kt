package dev.tachyon.android.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import coil3.SingletonImageLoader
import coil3.request.ImageRequest
import coil3.request.SuccessResult
import coil3.request.allowHardware
import coil3.toBitmap
import dev.tachyon.android.data.Art
import dev.tachyon.android.util.Urls
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * How dark the layer over art must be for white text on it to stay readable (WCAG 4.5:1). White
 * text needs the light behind it at or under ~0.18 relative luminance; a layer of alpha `a` over art
 * of luminance `L` leaves `L·(1−a)`. Dark art gets a light touch, bright (white) art a heavy one.
 */
object ArtContrast {
    const val MIN = 0.35f
    const val MAX = 0.88f
    private const val TARGET = 0.16f

    fun scrimFor(luminance: Float): Float {
        if (luminance <= TARGET) return MIN
        return (1f - TARGET / luminance).coerceIn(MIN, MAX)
    }

    /** Relative luminance (sRGB, WCAG) of one 0xRRGGBB pixel. */
    fun luminance(rgb: Int): Float {
        fun ch(v: Int): Float {
            val c = v / 255f
            return if (c <= 0.03928f) c / 12.92f else Math.pow(((c + 0.055f) / 1.055f).toDouble(), 2.4).toFloat()
        }
        return 0.2126f * ch((rgb shr 16) and 0xFF) + 0.7152f * ch((rgb shr 8) and 0xFF) + 0.0722f * ch(rgb and 0xFF)
    }

    /** The brightest of the average and the 75th percentile: a bright patch under text counts. */
    fun of(pixels: IntArray): Float {
        if (pixels.isEmpty()) return 0f
        val ls = pixels.map(::luminance).sorted()
        return maxOf(ls.average().toFloat(), ls[(ls.size * 3) / 4])
    }
}

/** The scrim alpha for this art's backdrop (worked out from a tiny copy); MIN until it's known. */
@Composable
fun rememberArtScrim(art: Art): Float {
    val context = LocalContext.current
    val media = LocalMedia.current
    val url = Urls.media(media.base, art.backdrop ?: art.thumb, media.token, 64)
    var alpha by remember(url) { mutableFloatStateOf(ArtContrast.MAX) }
    LaunchedEffect(url) {
        if (url == null) { alpha = ArtContrast.MIN; return@LaunchedEffect }
        val l = runCatching {
            val r = SingletonImageLoader.get(context).execute(ImageRequest.Builder(context).data(url).size(24).allowHardware(false).build())
            val bmp = (r as? SuccessResult)?.image?.toBitmap() ?: return@runCatching null
            withContext(Dispatchers.Default) {
                val px = IntArray(bmp.width * bmp.height)
                bmp.getPixels(px, 0, bmp.width, 0, 0, bmp.width, bmp.height)
                ArtContrast.of(px)
            }
        }.getOrNull()
        alpha = l?.let(ArtContrast::scrimFor) ?: ArtContrast.MAX
    }
    return alpha
}
