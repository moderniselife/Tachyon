package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import dev.tachyon.android.util.CropFocus
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import dev.tachyon.android.data.Art
import dev.tachyon.android.data.Load
import dev.tachyon.android.data.TitleCard
import dev.tachyon.android.util.Format
import dev.tachyon.android.util.Urls

/** What names a card to [rememberFocus]: its row (null: the screen has one list) and the title. */
fun focusKey(surface: String?, id: String): String = "${surface ?: ""}/$id"

enum class ArtKind { Poster, Backdrop, Thumb }

/** Coloured stand-in (art.bg / art.ink) that the real image fades in over. */
@Composable
fun ArtBox(
    art: Art,
    title: String,
    kind: ArtKind,
    modifier: Modifier = Modifier,
    corner: Dp = 14.dp,
    titleSize: Int = 17,
    showTitleWhenEmpty: Boolean = true,
    scrim: Boolean = false,
    content: @Composable BoxScope.() -> Unit = {},
) {
    val media = LocalMedia.current
    val url = when (kind) {
        ArtKind.Poster -> art.poster ?: null
        ArtKind.Backdrop -> art.backdrop ?: art.thumb
        ArtKind.Thumb -> art.thumb ?: art.backdrop
    }
    val width = when (kind) { ArtKind.Poster -> 400; ArtKind.Backdrop -> 1280; ArtKind.Thumb -> 640 }
    val full = Urls.media(media.base, url, media.token, width)
    val bg = Format.parseColor(art.bg, TColors.Fill)
    var loaded by remember(full) { mutableStateOf(false) }
    // A backdrop cropped to this box keeps its focus point (a face) in view: the crop is placed from
    // the picture's own shape and the box's, instead of always centred.
    val focus = if (url != null && url == art.backdrop) art.backdropFocus else null
    var boxSize by remember { mutableStateOf(androidx.compose.ui.unit.IntSize.Zero) }
    var imageAspect by remember(full) { mutableStateOf(16f / 9f) }
    val alignment = if (focus != null && boxSize.width > 0 && boxSize.height > 0) {
        val (px, py) = CropFocus.position(focus.x, focus.y, imageAspect, boxSize.width.toFloat() / boxSize.height)
        androidx.compose.ui.BiasAlignment(CropFocus.bias(px), CropFocus.bias(py))
    } else Alignment.Center
    // Until art arrives (or for a title with none yet): a dark card lit by the title's own colour,
    // the name in white. A flat pastel slab with tinted text looked unfinished.
    val night = Color(0xFF07080D)
    val card = Brush.linearGradient(listOf(lerp(night, bg, 0.5f), lerp(night, bg, 0.12f), night))
    Box(modifier.clip(RoundedCornerShape(corner)).background(card).onSizeChanged { boxSize = it }) {
        if (full != null) {
            AsyncImage(
                model = ImageRequest.Builder(LocalContext.current).data(full).build(),
                contentDescription = null,
                contentScale = ContentScale.Crop,
                alignment = alignment,
                modifier = Modifier.matchParentSize(),
                onSuccess = {
                    loaded = true
                    val size = it.painter.intrinsicSize
                    if (size.width > 0f && size.height > 0f && size.width.isFinite() && size.height.isFinite()) imageAspect = size.width / size.height
                },
            )
        }
        if (scrim) Box(Modifier.matchParentSize().background(Brush.verticalGradient(listOf(Color.Transparent, Color(0x99000000)))))
        if (showTitleWhenEmpty && !loaded) {
            Box(Modifier.matchParentSize().padding(10.dp), contentAlignment = Alignment.BottomStart) {
                Text(
                    title, color = TColors.Text, fontFamily = Display, fontWeight = FontWeight.Bold,
                    fontSize = titleSize.sp, lineHeight = (titleSize * 1.05f).sp, maxLines = 4, overflow = TextOverflow.Ellipsis,
                )
            }
        }
        content()
    }
}

@Composable
fun BadgePill(badge: String?, modifier: Modifier = Modifier, small: Boolean = false) {
    val color = TColors.badge(badge) ?: return
    val label = Format.badgeLabel(badge)?.lowercase()?.replaceFirstChar { it.uppercase() } ?: return
    Text(
        label, color = TColors.Text, fontWeight = FontWeight.SemiBold, fontSize = if (small) 10.sp else 12.sp,
        modifier = modifier.glass(CircleShape, GlassWeight.Thin).background(color.copy(alpha = 0.30f), CircleShape).padding(horizontal = 9.dp, vertical = 4.dp),
        maxLines = 1,
    )
}

/** 3dp accent progress bar inside the bottom edge of a card. */
@Composable
fun ProgressBar(fraction: Float, modifier: Modifier = Modifier, height: Dp = 3.dp) {
    val accent = LocalAccent.current
    Box(modifier.fillMaxWidth().height(height).background(Color(0x40FFFFFF))) {
        Box(Modifier.fillMaxWidth(fraction.coerceIn(0f, 1f)).fillMaxHeight().background(accent))
    }
}

@Composable
fun PosterCard(card: TitleCard, onClick: () -> Unit, modifier: Modifier = Modifier, surface: String? = null, slot: Int = 0, pill: dev.tachyon.android.data.SearchPill? = null, onPill: (() -> Unit)? = null) {
    val tv = LocalIsTv.current
    val link = rememberChipLink()
    val w = if (tv) 112.dp else 124.dp
    Column(modifier.width(w).impression(card, surface, slot), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        ArtBox(
            card.art, card.title, ArtKind.Poster,
            Modifier.width(w).aspectRatio(2f / 3f).chipHost(if (pill != null) link else null, tv).rememberFocus(focusKey(surface, card.id)).tvClickable(14f, tv) { recordOpened(card, surface, slot); onClick() }
                .then(if (pill != null) Modifier.semantics { contentDescription = "${card.title}${if (card.year != null) ", ${card.year}" else ""}, in the library" } else Modifier),
            corner = 14.dp, titleSize = if (tv) 14 else 15,
        ) {
            BadgePill(card.badge, Modifier.align(Alignment.TopStart).padding(8.dp), small = true)
            if (pill != null) SearchPillChip(pill, Modifier.align(Alignment.BottomStart), "Play ${card.title}", link = link, onClick = onPill)
            card.progress?.takeIf { it > 0 }?.let { ProgressBar(it.toFloat(), Modifier.align(Alignment.BottomCenter)) }
        }
        Column(verticalArrangement = Arrangement.spacedBy(1.dp)) {
            Text(card.title, color = TColors.Text, fontSize = 13.sp, lineHeight = 17.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (card.meta.isNotBlank()) Text(card.meta, color = TColors.Ink2, fontSize = 12.sp, lineHeight = 16.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

@Composable
fun LandscapeCard(card: TitleCard, onClick: () -> Unit, modifier: Modifier = Modifier, surface: String? = null, slot: Int = 0, onInfo: (() -> Unit)? = null, onLongPress: (() -> Unit)? = null) {
    val tv = LocalIsTv.current
    val w = if (tv) 180.dp else 208.dp
    val name = if (card.isEpisode) (card.showTitle ?: card.title) else card.title
    Column(modifier.width(w).impression(card, surface, slot), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        ArtBox(
            card.art, if (card.isEpisode) (card.showTitle ?: card.title) else card.title, ArtKind.Thumb,
            Modifier.width(w).aspectRatio(16f / 9f).rememberFocus(focusKey(surface, card.id)).tvClickableLong(16f, tv, onLongPress) { recordOpened(card, surface, slot); onClick() }, corner = 16.dp, titleSize = if (tv) 15 else 17,
        ) {
            card.progress?.takeIf { it > 0 }?.let { ProgressBar(it.toFloat(), Modifier.align(Alignment.BottomCenter)) }
            // Touch: the (i) sits on the picture's corner. On a TV it is in the name line below instead,
            // so the picture keeps its one focus ring and Down from it reaches the (i).
            if (onInfo != null && !tv) InfoChip(name, onInfo, Modifier.align(Alignment.TopEnd))
        }
        Column(verticalArrangement = Arrangement.spacedBy(1.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(name, color = TColors.Text, fontSize = 13.sp, lineHeight = 17.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                if (onInfo != null && tv) InfoChip(name, onInfo)
            }
            val line = if (card.isEpisode) Format.episodeLine(card) else card.meta
            Text(line, color = TColors.Ink2, fontSize = 12.sp, lineHeight = 16.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** The small (i) on a Continue watching card: opens the title's page so another episode can be picked.
 *  A 44dp touch target around a 28dp glass circle; a separate focus stop on a TV. */
@Composable
fun InfoChip(title: String, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val tv = LocalIsTv.current
    Box(
        modifier.size(if (tv) 28.dp else 44.dp).tvClickable(999f, tv, onClick).semantics { contentDescription = "More about $title"; role = androidx.compose.ui.semantics.Role.Button },
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.size(28.dp).glass(CircleShape), contentAlignment = Alignment.Center) {
            androidx.compose.material3.Icon(TIcons.Info, contentDescription = null, tint = TColors.Text, modifier = Modifier.size(16.dp))
        }
    }
}

@Composable
fun Section(title: String, modifier: Modifier = Modifier, onTitle: (() -> Unit)? = null, content: @Composable () -> Unit) {
    val tv = LocalIsTv.current
    Column(modifier, verticalArrangement = Arrangement.spacedBy(if (tv) 9.dp else 10.dp)) {
        val pad = Modifier.padding(horizontal = if (tv) 48.dp else 20.dp)
        if (onTitle != null) {
            // The row's title is its "See all" (docs/design.md).
            Row(pad.tvClickable(8f, tv, onTitle).padding(vertical = 2.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(title, style = androidx.compose.material3.MaterialTheme.typography.headlineMedium)
                androidx.compose.material3.Icon(TIcons.Chevron, contentDescription = "See all", tint = TColors.Ink3, modifier = Modifier.size(if (tv) 18.dp else 16.dp))
            }
        } else {
            Text(title, style = androidx.compose.material3.MaterialTheme.typography.headlineMedium, modifier = pad)
        }
        content()
    }
}

@Composable
fun Spinner(modifier: Modifier = Modifier) {
    Box(modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        CircularProgressIndicator(color = LocalAccent.current, strokeWidth = 3.dp)
    }
}

@Composable
fun ErrorView(message: String, onRetry: (() -> Unit)?, modifier: Modifier = Modifier) {
    val tv = LocalIsTv.current
    Column(modifier.fillMaxSize().padding(32.dp), verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally) {
        Text(message, color = TColors.Muted2, fontSize = if (tv) 18.sp else 15.sp)
        if (onRetry != null) {
            Spacer(Modifier.height(16.dp))
            TButton("Try again", onClick = onRetry, primary = true)
        }
    }
}

@Composable
fun <T> LoadView(state: Load<T>, onRetry: (() -> Unit)? = null, content: @Composable (T) -> Unit) {
    when (state) {
        is Load.Loading -> Spinner()
        is Load.Err -> ErrorView(state.message, onRetry)
        is Load.Ok -> content(state.value)
    }
}

@Composable
fun TButton(
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    primary: Boolean = false,
    selected: Boolean = false,
    leading: (@Composable () -> Unit)? = null,
    enabled: Boolean = true,
) {
    val tv = LocalIsTv.current
    val accent = LocalAccent.current
    val fg = if (primary) TColors.Ground else TColors.Text
    val shape = CircleShape
    val surface = if (primary) Modifier.clip(shape).background(TColors.Text) else Modifier.glass(shape, if (selected) GlassWeight.Thin else GlassWeight.Regular)
    Row(
        modifier
            // As tall as an icon button on a TV: a button in a row with shorter neighbours has the taller
            // ones "below" it, and the D-pad's Down went sideways to them instead of down the page.
            .then(if (tv) Modifier.heightIn(min = 52.dp) else Modifier)
            .tvClickable(999f, tv) { if (enabled) onClick() }
            .then(surface)
            .then(if (selected) Modifier.background(accent.copy(alpha = 0.22f), shape) else Modifier)
            .padding(horizontal = if (tv) 24.dp else 20.dp, vertical = if (tv) 12.dp else 12.dp),
        // centred, so a full-width button reads as one (8dp between icon and label)
        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        leading?.invoke()
        Text(label, color = fg.copy(alpha = if (enabled) 1f else 0.5f), fontWeight = if (primary) FontWeight.SemiBold else FontWeight.Medium, fontSize = 15.sp, maxLines = 1)
    }
}

/** The small set of icons the title page's round buttons use, drawn as strokes. */
enum class TIcon { Plus, Check, Heart, HeartFilled, ThumbDown, ThumbDownFilled, Download, More, Share }

@Composable
internal fun TIconGlyph(icon: TIcon, color: Color, size: Dp) {
    androidx.compose.foundation.Canvas(Modifier.size(size)) {
        val w = this.size.width
        val stroke = androidx.compose.ui.graphics.drawscope.Stroke(width = w * 0.09f, cap = androidx.compose.ui.graphics.StrokeCap.Round, join = androidx.compose.ui.graphics.StrokeJoin.Round)
        fun p(x: Float, y: Float) = androidx.compose.ui.geometry.Offset(x * w, y * w)
        when (icon) {
            TIcon.Plus -> { drawLine(color, p(0.5f, 0.2f), p(0.5f, 0.8f), stroke.width, stroke.cap); drawLine(color, p(0.2f, 0.5f), p(0.8f, 0.5f), stroke.width, stroke.cap) }
            TIcon.Check -> drawPath(androidx.compose.ui.graphics.Path().apply { moveTo(0.2f * w, 0.52f * w); lineTo(0.42f * w, 0.72f * w); lineTo(0.8f * w, 0.3f * w) }, color, style = stroke)
            TIcon.Heart, TIcon.HeartFilled -> {
                val heart = androidx.compose.ui.graphics.Path().apply {
                    moveTo(0.5f * w, 0.82f * w)
                    cubicTo(0.12f * w, 0.56f * w, 0.1f * w, 0.32f * w, 0.28f * w, 0.24f * w)
                    cubicTo(0.4f * w, 0.18f * w, 0.48f * w, 0.26f * w, 0.5f * w, 0.32f * w)
                    cubicTo(0.52f * w, 0.26f * w, 0.6f * w, 0.18f * w, 0.72f * w, 0.24f * w)
                    cubicTo(0.9f * w, 0.32f * w, 0.88f * w, 0.56f * w, 0.5f * w, 0.82f * w)
                    close()
                }
                if (icon == TIcon.HeartFilled) drawPath(heart, color) else drawPath(heart, color, style = stroke)
            }
            TIcon.ThumbDown, TIcon.ThumbDownFilled -> {
                // a hand pointing down: the cuff on the right, the thumb towards the bottom
                val hand = androidx.compose.ui.graphics.Path().apply {
                    moveTo(0.68f * w, 0.2f * w)
                    lineTo(0.36f * w, 0.2f * w)
                    cubicTo(0.3f * w, 0.2f * w, 0.27f * w, 0.24f * w, 0.26f * w, 0.28f * w)
                    lineTo(0.2f * w, 0.54f * w)
                    cubicTo(0.19f * w, 0.6f * w, 0.23f * w, 0.64f * w, 0.29f * w, 0.64f * w)
                    lineTo(0.44f * w, 0.64f * w)
                    lineTo(0.41f * w, 0.76f * w)
                    cubicTo(0.4f * w, 0.82f * w, 0.47f * w, 0.86f * w, 0.51f * w, 0.82f * w)
                    lineTo(0.68f * w, 0.6f * w)
                    close()
                }
                if (icon == TIcon.ThumbDownFilled) drawPath(hand, color) else drawPath(hand, color, style = stroke)
                drawLine(color, p(0.76f, 0.2f), p(0.76f, 0.6f), stroke.width, stroke.cap)
            }
            TIcon.Download -> {
                drawLine(color, p(0.5f, 0.18f), p(0.5f, 0.62f), stroke.width, stroke.cap)
                drawPath(androidx.compose.ui.graphics.Path().apply { moveTo(0.3f * w, 0.44f * w); lineTo(0.5f * w, 0.64f * w); lineTo(0.7f * w, 0.44f * w) }, color, style = stroke)
                drawLine(color, p(0.22f, 0.82f), p(0.78f, 0.82f), stroke.width, stroke.cap)
            }
            TIcon.Share -> {
                drawLine(color, p(0.5f, 0.64f), p(0.5f, 0.14f), stroke.width, stroke.cap)
                drawPath(androidx.compose.ui.graphics.Path().apply { moveTo(0.32f * w, 0.32f * w); lineTo(0.5f * w, 0.14f * w); lineTo(0.68f * w, 0.32f * w) }, color, style = stroke)
                drawPath(androidx.compose.ui.graphics.Path().apply { moveTo(0.3f * w, 0.46f * w); lineTo(0.2f * w, 0.46f * w); lineTo(0.2f * w, 0.84f * w); lineTo(0.8f * w, 0.84f * w); lineTo(0.8f * w, 0.46f * w); lineTo(0.7f * w, 0.46f * w) }, color, style = stroke)
            }
            TIcon.More -> listOf(0.24f, 0.5f, 0.76f).forEach { x -> drawCircle(color, radius = w * 0.075f, center = p(x, 0.5f)) }
        }
    }
}

/** A round glass button holding just an icon (watchlist, favourite, download, more). */
@Composable
fun TIconButton(icon: TIcon, description: String, onClick: () -> Unit, modifier: Modifier = Modifier, selected: Boolean = false) {
    val tv = LocalIsTv.current
    val accent = LocalAccent.current
    val size = if (tv) 52.dp else 46.dp
    Box(
        modifier
            .size(size)
            .semantics { contentDescription = description; role = androidx.compose.ui.semantics.Role.Button }
            .tvClickable(999f, tv) { onClick() }
            .glass(CircleShape, if (selected) GlassWeight.Thin else GlassWeight.Regular)
            .then(if (selected) Modifier.background(accent.copy(alpha = 0.22f), CircleShape) else Modifier),
        contentAlignment = Alignment.Center,
    ) {
        TIconGlyph(icon, TColors.Text, if (tv) 24.dp else 22.dp)
    }
}

@Composable
fun Chip(label: String, selected: Boolean, icon: androidx.compose.ui.graphics.vector.ImageVector? = null, onClick: () -> Unit) {
    val tv = LocalIsTv.current
    val accent = LocalAccent.current
    val tint = if (selected) TColors.Text else TColors.Ink2
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .tvClickable(999f, tv, onClick)
            .glass(CircleShape, GlassWeight.Thin)
            .then(if (selected) Modifier.background(accent.copy(alpha = 0.28f), CircleShape) else Modifier)
            .padding(horizontal = 16.dp, vertical = 8.dp),
    ) {
        if (icon != null) androidx.compose.material3.Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.padding(end = 8.dp).size(16.dp))
        Text(label, color = tint, fontSize = 14.sp, fontWeight = FontWeight.Medium, maxLines = 1)
    }
}

@Composable
fun Avatar(name: String, size: Dp = 44.dp, modifier: Modifier = Modifier, color: Color? = null, icon: String? = null) {
    val bg = if (color != null) Modifier.background(color) else Modifier.background(androidx.compose.ui.graphics.Brush.linearGradient(listOf(Color(0xFF8FA2FF), Color(0xFF4E62D8))))
    Box(modifier.size(size).clip(CircleShape).then(bg), contentAlignment = Alignment.Center) {
        Text(dev.tachyon.android.util.ProfileLook.mark(name, icon), color = if (color != null) TColors.Ground else TColors.Text, fontWeight = FontWeight.SemiBold, fontSize = (size.value * 0.4f).sp)
    }
}

@Composable
fun TTextField(
    value: String,
    onChange: (String) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    password: Boolean = false,
    keyboardOptions: androidx.compose.foundation.text.KeyboardOptions = androidx.compose.foundation.text.KeyboardOptions.Default,
    keyboardActions: androidx.compose.foundation.text.KeyboardActions = androidx.compose.foundation.text.KeyboardActions.Default,
    singleLine: Boolean = true,
) {
    val tv = LocalIsTv.current
    val accent = LocalAccent.current
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(label, color = TColors.Ink2, fontSize = 13.sp, fontWeight = FontWeight.Medium)
        var focused by remember { mutableStateOf(false) }
        BasicTextField(
            value = value, onValueChange = onChange, singleLine = singleLine,
            textStyle = androidx.compose.ui.text.TextStyle(color = TColors.Text, fontSize = if (tv) 17.sp else 16.sp, fontFamily = Inter),
            cursorBrush = SolidColor(accent),
            visualTransformation = if (password) PasswordVisualTransformation() else VisualTransformation.None,
            keyboardOptions = keyboardOptions, keyboardActions = keyboardActions,
            modifier = Modifier
                .fillMaxWidth()
                .onFocusChanged { focused = it.isFocused }
                .glass(RoundedCornerShape(16.dp), GlassWeight.Thin)
                .then(if (focused) Modifier.background(accent.copy(alpha = 0.10f), RoundedCornerShape(16.dp)) else Modifier)
                .padding(horizontal = 16.dp, vertical = 14.dp),
        )
    }
}

/** A small glass capsule action (an episode's download or watched state). */
@Composable
fun SmallPill(label: String, on: Boolean, onClick: () -> Unit) {
    Text(
        label, color = if (on) LocalAccent.current else TColors.Ink2, fontSize = 12.sp, fontWeight = FontWeight.Medium,
        modifier = Modifier.tvClickable(999f, LocalIsTv.current, onClick).glass(androidx.compose.foundation.shape.CircleShape, GlassWeight.Thin).padding(horizontal = 12.dp, vertical = 7.dp),
    )
}
