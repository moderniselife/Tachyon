package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.tachyon.android.data.Hero
import dev.tachyon.android.data.HomeData
import dev.tachyon.android.data.TitleCard
import dev.tachyon.android.util.Format

data class HomeActions(val play: (String) -> Unit, val open: (TitleCard) -> Unit, val openId: (String) -> Unit)

@Composable
fun HomeScreen(vm: HomeVm, actions: HomeActions, header: @Composable () -> Unit) {
    val tv = LocalIsTv.current
    LoadView(vm.state, onRetry = vm::refresh) { data ->
        val pad = if (tv) 48.dp else 20.dp
        val heroFocus = remember { FocusRequester() }
        LaunchedEffect(data.hero?.id) { if (tv && data.hero != null) runCatching { heroFocus.requestFocus() } }
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 32.dp), verticalArrangement = Arrangement.spacedBy(if (tv) 18.dp else 22.dp)) {
            item { header() }
            data.hero?.let { hero ->
                item { if (tv) TvHero(hero, actions, heroFocus) else PhoneHero(hero, actions) }
            }
            if (data.hero == null && data.rows.isEmpty()) {
                item { Text("Nothing here yet. Add a library on your server.", color = TColors.Muted, modifier = Modifier.padding(pad)) }
            }
            items(data.rows, key = { it.id }) { row ->
                if (row.items.isNotEmpty()) {
                    Section(row.title) {
                        LazyRow(
                            Modifier.focusGroup(),
                            contentPadding = PaddingValues(horizontal = pad, vertical = 8.dp),
                            horizontalArrangement = Arrangement.spacedBy(if (tv) 12.dp else 12.dp),
                        ) {
                            items(row.items, key = { it.id }) { c ->
                                if (row.landscape) LandscapeCard(c, { actions.open(c) }) else PosterCard(c, { actions.open(c) })
                            }
                        }
                    }
                }
            }
        }
    }
}

private fun Hero.resumeLine(): String {
    val n = next
    return when {
        n != null && (n.positionMs ?: 0) > 0 -> "Resume ${n.code ?: ""}".trim() + (n.durationMs?.let { d -> " · ${Format.left(d, n.positionMs)}" } ?: "")
        n != null -> "Play ${n.code ?: ""}".trim()
        else -> "Play"
    }
}

@Composable
private fun PhoneHero(hero: Hero, a: HomeActions) {
    val target = hero.next?.id ?: hero.id.takeIf { hero.kind == "movie" }
    ArtBox(
        hero.art, hero.title, ArtKind.Backdrop,
        Modifier.padding(horizontal = 20.dp).fillMaxWidth().height(220.dp).tvClickable(20f, false) { if (target != null) a.play(target) else a.openId(hero.id) },
        corner = 20.dp, showTitleWhenEmpty = false, scrim = true,
    ) {
        Column(Modifier.align(Alignment.BottomStart).padding(18.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            BadgePill(hero.badge)
            val ink = Format.parseColor(hero.art.ink, TColors.Text)
            Text(hero.title, fontFamily = SpaceGrotesk, fontWeight = FontWeight.Bold, fontSize = 36.sp, lineHeight = 36.sp, color = ink, letterSpacing = (-1).sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text("> " + hero.resumeLine(), color = ink, fontSize = 14.sp)
        }
    }
}

@Composable
private fun TvHero(hero: Hero, a: HomeActions, focus: FocusRequester) {
    val accent = LocalAccent.current
    Box(Modifier.fillMaxWidth().height(250.dp)) {
        // backdrop fades into the ground on the left
        ArtBox(hero.art, hero.title, ArtKind.Backdrop, Modifier.align(Alignment.CenterEnd).fillMaxWidth(0.62f).fillMaxHeight(), corner = 0.dp, showTitleWhenEmpty = false) {
            Box(Modifier.matchParentSize().background(Brush.horizontalGradient(listOf(TColors.Ground, Color.Transparent))))
            Box(Modifier.matchParentSize().background(Brush.verticalGradient(listOf(Color.Transparent, TColors.Ground))))
        }
        Column(Modifier.padding(horizontal = 48.dp, vertical = 12.dp).fillMaxWidth(0.55f), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                BadgePill(hero.badge)
                Text(listOfNotNull(hero.label.takeIf { it.isNotBlank() }, hero.meta.takeIf { it.isNotBlank() }).joinToString(" · "), color = TColors.Muted, fontSize = 14.sp)
            }
            Text(hero.title, fontFamily = SpaceGrotesk, fontWeight = FontWeight.Bold, fontSize = 48.sp, lineHeight = 48.sp, letterSpacing = (-1.5).sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
            hero.overview?.let { Text(it, color = TColors.Muted2, fontSize = 14.sp, lineHeight = 20.sp, maxLines = 3, overflow = TextOverflow.Ellipsis) }
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.padding(top = 4.dp).focusGroup()) {
                val target = hero.next?.id ?: hero.id.takeIf { hero.kind == "movie" }
                TButton(hero.resumeLine(), { if (target != null) a.play(target) else a.openId(hero.id) }, Modifier.focusRequester(focus), primary = true)
                if (hero.kind != "movie") TButton("Episodes", { a.openId(hero.id) }) else TButton("Details", { a.openId(hero.id) })
            }
        }
    }
}
