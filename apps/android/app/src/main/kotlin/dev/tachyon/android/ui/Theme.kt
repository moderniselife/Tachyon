package dev.tachyon.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.tachyon.android.R

object TColors {
    /** night: the canvas under everything. */
    val Ground = Color(0xFF05060A)
    /** ink: primary text and icons. */
    val Text = Color(0xFFF7F8FC)
    /** ink-2 (68 %) and ink-3 (44 %). */
    val Muted = Color(0xADF0F3FF)
    val Muted2 = Color(0xADF0F3FF)
    val Dim = Color(0x70F0F3FF)
    val Ink2 = Muted
    val Ink3 = Dim
    val Live = Color(0xFFFF453A)
    val Surface = Color(0x1FFFFFFF)
    val Surface2 = Color(0x14FFFFFF)
    val Surface3 = Color(0xFF05060A)
    val Line = Color(0x24FFFFFF)
    val Fill = Color(0x1AFFFFFF)
    val BingeReady = Color(0xFF60A5FA)
    val NewEpisode = Color(0xFFA78BFA)
    val Returning = Color(0xFFFBBF24)
    val NewSeries = Color(0xFF4ADE80)
    val Ended = Color(0xFF94A3B8)

    fun badge(b: String?): Color? = when (b) {
        "binge-ready" -> BingeReady
        "new-episode" -> NewEpisode
        "returning" -> Returning
        "new-series" -> NewSeries
        "ended" -> Ended
        else -> null
    }
}

/** Shared motion: spring-like ease cubic-bezier(0.2, 0.8, 0.2, 1). */
val TEase = androidx.compose.animation.core.CubicBezierEasing(0.2f, 0.8f, 0.2f, 1f)

@OptIn(androidx.compose.ui.text.ExperimentalTextApi::class)
private fun variable(res: Int, w: Int) = Font(res, FontWeight(w), variationSettings = FontVariation.Settings(FontVariation.weight(w)))

val Display = FontFamily(listOf(500, 600, 700).map { variable(R.font.instrument_sans, it) })
val Inter = FontFamily(listOf(400, 500, 600).map { variable(R.font.inter, it) })

val LocalAccent = compositionLocalOf { Color(0xFF8AA9FF) }
val LocalIsTv = compositionLocalOf { false }

/** Server address + token, so image/stream URLs can be built anywhere. */
data class MediaCtx(val base: String = "", val token: String? = null)
val LocalMedia = compositionLocalOf { MediaCtx() }

@Composable
fun TachyonTheme(accent: Color, isTv: Boolean, content: @Composable () -> Unit) {
    val scheme = darkColorScheme(
        primary = accent, onPrimary = TColors.Ground,
        background = TColors.Ground, onBackground = TColors.Text,
        surface = TColors.Ground, onSurface = TColors.Text,
        surfaceVariant = TColors.Surface2, onSurfaceVariant = TColors.Muted,
        secondaryContainer = TColors.Fill, onSecondaryContainer = TColors.Text,
        outline = TColors.Line,
    )
    val base = TextStyle(fontFamily = Inter, color = TColors.Text)
    val typography = Typography(
        displayLarge = base.copy(fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (isTv) 52.sp else 40.sp, letterSpacing = (-1.2).sp, lineHeight = if (isTv) 54.sp else 42.sp),
        headlineMedium = base.copy(fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = if (isTv) 22.sp else 19.sp),
        titleMedium = base.copy(fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = if (isTv) 18.sp else 16.sp),
        bodyLarge = base.copy(fontSize = if (isTv) 16.sp else 15.sp, lineHeight = if (isTv) 24.sp else 22.sp),
        bodyMedium = base.copy(fontSize = if (isTv) 14.sp else 14.sp),
        labelLarge = base.copy(fontWeight = FontWeight.Medium, fontSize = if (isTv) 16.sp else 14.sp),
        labelMedium = base.copy(fontWeight = FontWeight.Medium, fontSize = if (isTv) 14.sp else 12.sp),
        labelSmall = base.copy(fontWeight = FontWeight.Medium, fontSize = if (isTv) 13.sp else 11.sp),
    )
    CompositionLocalProvider(LocalAccent provides accent, LocalIsTv provides isTv) {
        MaterialTheme(colorScheme = scheme, typography = typography, content = content)
    }
}

/**
 * Focus = lift (scale 1.08 on TV, 1.04 elsewhere, spring) + a light edge. On touch devices it only
 * appears for keyboard / D-pad navigation.
 */
fun Modifier.focusRing(cornerDp: Float = 12f, tv: Boolean): Modifier = composed {
    var focused by remember { mutableStateOf(false) }
    val scale by androidx.compose.animation.core.animateFloatAsState(
        if (focused) (if (tv) 1.08f else 1.04f) else 1f,
        androidx.compose.animation.core.spring(dampingRatio = 0.72f, stiffness = 380f), label = "focusScale",
    )
    val edge by androidx.compose.animation.core.animateFloatAsState(if (focused) 1f else 0f, androidx.compose.animation.core.tween(160, easing = TEase), label = "focusEdge")
    this
        .onFocusChanged { focused = it.isFocused }
        .graphicsLayer { scaleX = scale; scaleY = scale }
        .drawWithContent {
            drawContent()
            if (edge > 0f) {
                // Held off the content (art, the text under a card) so the ring never touches it.
                val w = (if (tv) 2.5f else 1.5f).dp.toPx()
                val gap = (if (tv) 6f else 3f).dp.toPx()
                val o = gap + w / 2
                drawRoundRect(
                    TColors.Text.copy(alpha = 0.06f * edge), Offset(-gap, -gap), Size(size.width + 2 * gap, size.height + 2 * gap),
                    CornerRadius(cornerDp.dp.toPx() + gap),
                )
                drawRoundRect(
                    TColors.Text.copy(alpha = 0.92f * edge), Offset(-o, -o), Size(size.width + 2 * o, size.height + 2 * o),
                    CornerRadius(cornerDp.dp.toPx() + o), style = androidx.compose.ui.graphics.drawscope.Stroke(w),
                )
            }
        }
}

/** Clickable + D-pad focusable with the design's focus treatment. */
fun Modifier.tvClickable(cornerDp: Float = 12f, tv: Boolean, onClick: () -> Unit): Modifier =
    focusRing(cornerDp = cornerDp, tv = tv).clickable(
        interactionSource = null,
        indication = null,
        onClick = onClick,
    )
