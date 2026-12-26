package dev.tachyon.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.combinedClickable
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

/** "Quiet glass" tokens (docs/design.md). */
object TColors {
    /** ground: everything sits on this. */
    val Ground = Color(0xFF0B0C10)
    /** ink: primary text and icons. */
    val Text = Color(0xFFF2F3F5)
    /** ink-2 (68 %, about 7.8:1) and ink-3 (50 %, about 4.9:1: the dimmest text may be). */
    val Muted = Color(0xADF2F3F5)
    val Muted2 = Color(0xADF2F3F5)
    val Dim = Color(0x80F2F3F5)
    val Ink2 = Muted
    val Ink3 = Dim
    val Live = Color(0xFFFF5A4E)
    val Ready = Color(0xFF7BD8A4)
    val Wait = Color(0xFFE9C46A)
    val Surface = Color(0x14FFFFFF)
    val Surface2 = Color(0x0DFFFFFF)
    val Surface3 = Color(0xFF0B0C10)
    val Line = Color(0x14FFFFFF)
    /** fill-2: secondary buttons, unselected chips. */
    val Fill = Color(0x1AFFFFFF)
    /** fill: the rare tinted group (Browse tiles). */
    val Fill1 = Color(0x0DFFFFFF)
    /** The one frost, for what floats (tab bar, TV bar, menus). */
    val Frost = Color(0x9E121319)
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

/** Geist everywhere (docs/design.md); the names stay for existing call sites. */
val Display = FontFamily(listOf(400, 500, 600, 700, 800).map { variable(R.font.geist, it) })
val Inter = FontFamily(listOf(400, 500, 600, 700).map { variable(R.font.geist, it) })

val LocalAccent = compositionLocalOf { Color(0xFFA8B8FF) }
val LocalIsTv = compositionLocalOf { false }

/** Server address + token, so image/stream URLs can be built anywhere. */
data class MediaCtx(val base: String = "", val token: String? = null)
val LocalMedia = compositionLocalOf { MediaCtx() }

@OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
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
        displayLarge = base.copy(fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = if (isTv) 52.sp else 32.sp, letterSpacing = (-1.4).sp, lineHeight = if (isTv) 54.sp else 34.sp),
        headlineMedium = base.copy(fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = if (isTv) 22.sp else 17.sp, letterSpacing = (-0.25).sp),
        titleMedium = base.copy(fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = if (isTv) 18.sp else 16.sp),
        bodyLarge = base.copy(fontSize = if (isTv) 16.sp else 15.sp, lineHeight = if (isTv) 24.sp else 22.sp),
        bodyMedium = base.copy(fontSize = if (isTv) 14.sp else 14.sp),
        labelLarge = base.copy(fontWeight = FontWeight.Medium, fontSize = if (isTv) 16.sp else 14.sp),
        labelMedium = base.copy(fontWeight = FontWeight.Medium, fontSize = if (isTv) 14.sp else 12.sp),
        labelSmall = base.copy(fontWeight = FontWeight.Medium, fontSize = if (isTv) 13.sp else 11.sp),
    )
    val scrollSpec = if (isTv) CalmBringIntoView else androidx.compose.foundation.gestures.LocalBringIntoViewSpec.current
    CompositionLocalProvider(
        LocalAccent provides accent,
        LocalIsTv provides isTv,
        androidx.compose.foundation.gestures.LocalBringIntoViewSpec provides scrollSpec,
    ) {
        MaterialTheme(colorScheme = scheme, typography = typography, content = content)
    }
}

/**
 * Room to leave around a row of focusable things: on a TV the focus lift and ring draw up to ~15dp
 * outside an item, and a lazy row clips at its edges, so without this the focused pill is cut off.
 */
val FocusRoom: androidx.compose.ui.unit.Dp
    @Composable get() = if (LocalIsTv.current) 16.dp else 6.dp

/**
 * Focus = lift (scale 1.08 on TV, 1.04 elsewhere, spring) + a light edge. On touch devices it only
 * appears for keyboard / D-pad navigation.
 */
fun Modifier.focusRing(cornerDp: Float = 12f, tv: Boolean, grow: Float? = null): Modifier = composed {
    var focused by remember { mutableStateOf(false) }
    val scale by androidx.compose.animation.core.animateFloatAsState(
        if (focused) (grow ?: if (tv) 1.08f else 1.04f) else 1f,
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

/**
 * Clickable + D-pad focusable for pills inside a bar (the TV navigation): the focus is drawn inside
 * the pill (a soft fill and an inner edge) and nothing grows, so it never spills over the bar's edge
 * or gets cut off by it. [onLight]: the pill is the white chosen one, so the edge is dark.
 */
fun Modifier.tvInsetClickable(onLight: Boolean = false, onClick: () -> Unit): Modifier = composed {
    var focused by remember { mutableStateOf(false) }
    val edge by androidx.compose.animation.core.animateFloatAsState(if (focused) 1f else 0f, androidx.compose.animation.core.tween(160, easing = TEase), label = "navFocus")
    this
        .onFocusChanged { focused = it.isFocused }
        .drawWithContent {
            if (edge > 0f && !onLight) {
                drawRoundRect(TColors.Text.copy(alpha = 0.16f * edge), cornerRadius = CornerRadius(size.height / 2))
            }
            drawContent()
            if (edge > 0f) {
                val w = 2.dp.toPx()
                drawRoundRect(
                    (if (onLight) TColors.Ground else TColors.Text).copy(alpha = 0.9f * edge),
                    Offset(w / 2, w / 2), Size(size.width - w, size.height - w),
                    CornerRadius((size.height - w) / 2), style = androidx.compose.ui.graphics.drawscope.Stroke(w),
                )
            }
        }
        .clickable(interactionSource = null, indication = null, onClick = onClick)
}

/** Clickable + D-pad focusable with the design's focus treatment. */
fun Modifier.tvClickable(cornerDp: Float = 12f, tv: Boolean, onClick: () -> Unit): Modifier = tvClickable(cornerDp, tv, null, onClick)

/** The same, with how much it grows when focused ([grow]; null: the usual 1.08 on TV). */
fun Modifier.tvClickable(cornerDp: Float, tv: Boolean, grow: Float?, onClick: () -> Unit): Modifier =
    focusRing(cornerDp = cornerDp, tv = tv, grow = grow).clickable(
        interactionSource = null,
        indication = null,
        onClick = onClick,
    )

/** [tvClickable] that also answers a long press: a long touch, or Select/OK held on a remote (Compose's
 *  clickable only hears touch for that). The press that was a long one does not also click. */
@OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class, androidx.compose.ui.ExperimentalComposeUiApi::class)
fun Modifier.tvClickableLong(cornerDp: Float, tv: Boolean, onLongClick: (() -> Unit)?, onClick: () -> Unit): Modifier =
    if (onLongClick == null) tvClickable(cornerDp, tv, onClick = onClick)
    else composed {
        val latest = androidx.compose.runtime.rememberUpdatedState(onLongClick)
        var held = androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
        focusRing(cornerDp = cornerDp, tv = tv, grow = null)
            .onPreviewKeyEvent { e ->
                val k = e.key
                if (k != androidx.compose.ui.input.key.Key.DirectionCenter && k != androidx.compose.ui.input.key.Key.Enter && k != androidx.compose.ui.input.key.Key.NumPadEnter) return@onPreviewKeyEvent false
                when (e.type) {
                    androidx.compose.ui.input.key.KeyEventType.KeyDown -> {
                        // Held: the system repeats the key. The first repeat is the long press.
                        if (e.nativeKeyEvent.repeatCount > 0 || e.nativeKeyEvent.isLongPress) {
                            if (!held.value) { held.value = true; latest.value() }
                            true
                        } else false
                    }
                    androidx.compose.ui.input.key.KeyEventType.KeyUp -> if (held.value) { held.value = false; true } else false
                    else -> false
                }
            }
            .combinedClickable(interactionSource = null, indication = null, onLongClick = onLongClick, onClick = onClick)
    }
