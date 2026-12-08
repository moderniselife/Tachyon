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
import androidx.compose.ui.draw.drawBehind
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
    val Ground = Color(0xFF07080C)
    val Text = Color(0xFFF2F4F8)
    val Muted = Color(0xFF9AA3B2)
    val Muted2 = Color(0xFFC3C9D4)
    val Dim = Color(0xFF8A93A3)
    val Surface = Color(0xFF10131B)
    val Surface2 = Color(0xFF1A1E2A)
    val Surface3 = Color(0xFF0B0D13)
    val Line = Color(0x14FFFFFF)
    val Fill = Color(0x14FFFFFF)
    val BingeReady = Color(0xFF2563EB)
    val NewEpisode = Color(0xFF7C3AED)
    val Returning = Color(0xFFC2410C)
    val NewSeries = Color(0xFF15803D)
    val Ended = Color(0xFF475069)

    fun badge(b: String?): Color? = when (b) {
        "binge-ready" -> BingeReady
        "new-episode" -> NewEpisode
        "returning" -> Returning
        "new-series" -> NewSeries
        "ended" -> Ended
        else -> null
    }
}

@OptIn(androidx.compose.ui.text.ExperimentalTextApi::class)
private fun variable(res: Int, w: Int) = Font(res, FontWeight(w), variationSettings = FontVariation.Settings(FontVariation.weight(w)))

val SpaceGrotesk = FontFamily(listOf(500, 600, 700).map { variable(R.font.space_grotesk, it) })
val Inter = FontFamily(listOf(400, 500, 600).map { variable(R.font.inter, it) })

val LocalAccent = compositionLocalOf { Color(0xFF7C9CFF) }
val LocalIsTv = compositionLocalOf { false }

/** Server address + token, so image/stream URLs can be built anywhere. */
data class MediaCtx(val base: String = "", val token: String? = null)
val LocalMedia = compositionLocalOf { MediaCtx() }

@Composable
fun TachyonTheme(accent: Color, isTv: Boolean, content: @Composable () -> Unit) {
    val scheme = darkColorScheme(
        primary = accent, onPrimary = TColors.Ground,
        background = TColors.Ground, onBackground = TColors.Text,
        surface = TColors.Surface, onSurface = TColors.Text,
        surfaceVariant = TColors.Surface2, onSurfaceVariant = TColors.Muted,
        secondaryContainer = TColors.Surface2, onSecondaryContainer = TColors.Text,
        outline = TColors.Line,
    )
    val base = TextStyle(fontFamily = Inter, color = TColors.Text)
    val typography = Typography(
        displayLarge = base.copy(fontFamily = SpaceGrotesk, fontWeight = FontWeight.Bold, fontSize = if (isTv) 52.sp else 40.sp, letterSpacing = (-1).sp, lineHeight = if (isTv) 54.sp else 42.sp),
        headlineMedium = base.copy(fontFamily = SpaceGrotesk, fontWeight = FontWeight.SemiBold, fontSize = if (isTv) 22.sp else 19.sp),
        titleMedium = base.copy(fontFamily = SpaceGrotesk, fontWeight = FontWeight.SemiBold, fontSize = if (isTv) 18.sp else 16.sp),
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
 * The design's focus ring: a 4px ground-coloured gap then a 7px accent ring on TV (halved to dp),
 * thinner on touch devices where it only appears for keyboard / D-pad navigation.
 */
fun Modifier.focusRing(cornerDp: Float = 12f, tv: Boolean): Modifier = composed {
    var focused by remember { mutableStateOf(false) }
    val accent = LocalAccent.current
    val gap = if (tv) 2f else 1.5f
    val ring = if (tv) 3.5f else 2.5f
    this
        .onFocusChanged { focused = it.isFocused }
        .drawBehind {
            if (focused) {
                val g = gap.dp.toPx(); val r = ring.dp.toPx(); val c = cornerDp.dp.toPx()
                val outer = g + r
                drawRoundRect(accent, Offset(-outer, -outer), Size(size.width + outer * 2, size.height + outer * 2), CornerRadius(c + outer))
                drawRoundRect(TColors.Ground, Offset(-g, -g), Size(size.width + g * 2, size.height + g * 2), CornerRadius(c + g))
            }
        }
}

/** Clickable + D-pad focusable with the design's focus ring. */
fun Modifier.tvClickable(cornerDp: Float = 12f, tv: Boolean, onClick: () -> Unit): Modifier =
    focusRing(cornerDp = cornerDp, tv = tv).clickable(
        interactionSource = null,
        indication = null,
        onClick = onClick,
    )
