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
    // "Quiet glass" (docs/design.md): only what floats is frosted (Thick); everything else that used
    // to be glass is a flat, faint fill with no edge or highlight.
    if (weight != GlassWeight.Thick) return@composed Modifier.background(Color.White.copy(alpha = if (weight == GlassWeight.Thin) 0.05f else 0.08f), shape)
    val haze = LocalHaze.current
    val real = blurOk && haze != null
    val base = if (real) {
        Modifier.clip(shape).hazeChild(haze!!, HazeStyle(backgroundColor = night, tint = HazeTint(Color(0xFF121319).copy(alpha = 0.62f)), blurRadius = 24.dp, noiseFactor = 0f))
    } else {
        Modifier.background(Color(0xFF121319).copy(alpha = 0.94f), shape)
    }
    base.drawWithContent {
        drawContent()
        val outline = shape.createOutline(size, layoutDirection, this)
        drawOutline(outline, Color.White.copy(alpha = 0.12f), style = Stroke(0.5.dp.toPx()))
    }
}


/**
 * Full-screen ambient backdrop: the current art scaled 120 %, soft as if blurred 90dp, 55 % opacity under a night scrim.
 * The softness comes from fetching the picture tiny (160 px wide) and letting the GPU stretch it, so no blur effect
 * runs over a full-screen layer: that was the costliest thing drawn on a weak TV, on every frame of the 900 ms fade.
 */
@Composable
fun AmbientBackdrop(modifier: Modifier = Modifier) {
    val media = LocalMedia.current
    val art = LocalAmbient.current.art
    val url = Urls.media(media.base, art?.backdrop ?: art?.thumb ?: art?.poster, media.token, 160)
    Box(modifier.fillMaxSize().background(night)) {
        Crossfade(url, animationSpec = tween(900), label = "ambient") { u ->
            if (u != null) {
                AsyncImage(
                    model = ImageRequest.Builder(LocalContext.current).data(u).size(coil3.size.Size(160, 90)).build(),
                    contentDescription = null, contentScale = ContentScale.Crop, filterQuality = androidx.compose.ui.graphics.FilterQuality.Medium,
                    modifier = Modifier.fillMaxSize().graphicsLayer { scaleX = 1.2f; scaleY = 1.2f }.alpha(0.55f),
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
