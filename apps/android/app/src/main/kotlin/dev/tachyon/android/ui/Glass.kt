package dev.tachyon.android.ui

import android.os.Build
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import dev.chrisbanes.haze.HazeState
import dev.chrisbanes.haze.HazeStyle
import dev.chrisbanes.haze.HazeTint
import androidx.compose.ui.graphics.drawOutline
import dev.chrisbanes.haze.haze
import dev.chrisbanes.haze.hazeChild
import dev.tachyon.android.data.Art
import dev.tachyon.android.util.Urls

/** The three glass weights from docs/design.md. */
enum class GlassWeight { Thin, Regular, Thick }

/** What glass blurs: the ambient backdrop layer. Null where there is nothing to blur (player, dialogs). */
val LocalHaze = compositionLocalOf<HazeState?> { null }

/** The art the ambient backdrop currently shows; screens publish it with [AmbientArt]. */
class AmbientState { var art by mutableStateOf<Art?>(null) }
val LocalAmbient = compositionLocalOf { AmbientState() }

/** Publishes [art] as the ambient backdrop while the calling screen is on screen. */
@Composable
fun AmbientArt(art: Art?) {
    val ambient = LocalAmbient.current
    DisposableEffect(art) {
        ambient.art = art
        onDispose { if (ambient.art === art) ambient.art = null }
    }
}

/** Top safe-area inset in dp, so hero art can run under the status bar. */
val LocalTopInset = compositionLocalOf { 0.dp }

private val night = TColors.Ground
private val blurOk = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S

/**
 * Frosted glass: translucent white gradient, 1dp light edge and a top rim highlight. On API 31+ with a
 * [LocalHaze] source it blurs what is behind (Haze); otherwise it falls back to night at 82 %.
 */
fun Modifier.glass(shape: Shape, weight: GlassWeight = GlassWeight.Regular): Modifier = composed {
    val haze = LocalHaze.current
    val real = blurOk && haze != null
    val (top, bottom, edge, rim, blurDp) = when (weight) {
        GlassWeight.Thin -> GlassSpec(0.06f, 0.03f, 0.10f, 0.14f, 20)
        GlassWeight.Regular -> GlassSpec(0.12f, 0.05f, 0.14f, 0.28f, 30)
        GlassWeight.Thick -> GlassSpec(0.08f, 0.08f, 0.12f, 0.22f, 40)
    }
    val base = when {
        real && weight == GlassWeight.Thick -> Modifier.clip(shape).hazeChild(haze!!, HazeStyle(backgroundColor = night, tint = HazeTint(night.copy(alpha = 0.55f)), blurRadius = blurDp.dp, noiseFactor = 0f))
        real -> Modifier.clip(shape).hazeChild(haze!!, HazeStyle(backgroundColor = night, tint = HazeTint(Color.Transparent), blurRadius = blurDp.dp, noiseFactor = 0f))
        else -> Modifier.background(night.copy(alpha = 0.82f), shape)
    }
    base
        .drawWithContent {
            val outline = shape.createOutline(size, layoutDirection, this)
            drawOutline(outline, Brush.verticalGradient(listOf(Color.White.copy(alpha = top), Color.White.copy(alpha = bottom))))
            drawContent()
            // 1dp edge, brighter along the top (the inner highlight).
            val w = 1.dp.toPx()
            drawOutline(outline, Color.White.copy(alpha = edge), style = Stroke(w))
            drawOutline(outline, Brush.verticalGradient(0f to Color.White.copy(alpha = rim), 0.35f to Color.Transparent, endY = size.height), style = Stroke(w))
        }
}

private data class GlassSpec(val top: Float, val bottom: Float, val edge: Float, val rim: Float, val blur: Int)

/** Full-screen ambient backdrop: the current art scaled 120 %, blurred 90dp, 55 % opacity under a night scrim. */
@Composable
fun AmbientBackdrop(modifier: Modifier = Modifier) {
    val media = LocalMedia.current
    val art = LocalAmbient.current.art
    val url = Urls.media(media.base, art?.backdrop ?: art?.thumb ?: art?.poster, media.token, 640)
    Box(modifier.fillMaxSize().background(night)) {
        Crossfade(url, animationSpec = tween(900), label = "ambient") { u ->
            if (u != null) {
                AsyncImage(
                    model = ImageRequest.Builder(LocalContext.current).data(u).build(),
                    contentDescription = null, contentScale = ContentScale.Crop,
                    modifier = Modifier.fillMaxSize().graphicsLayer { scaleX = 1.2f; scaleY = 1.2f }.then(if (blurOk) Modifier.blur(90.dp) else Modifier).alpha(if (blurOk) 0.55f else 0.35f),
                )
            }
        }
        Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(night.copy(alpha = 0.2f), night.copy(alpha = 0.92f)))))
    }
}

/** Provides the haze state + ambient state, draws the ambient layer as the haze source, then [content] above it. */
@Composable
fun AmbientScaffold(content: @Composable () -> Unit) {
    val haze = remember { HazeState() }
    val ambient = remember { AmbientState() }
    CompositionLocalProvider(LocalHaze provides haze, LocalAmbient provides ambient) {
        Box(Modifier.fillMaxSize()) {
            Box(Modifier.fillMaxSize().haze(haze)) { AmbientBackdrop() }
            content()
        }
    }
}
