package dev.tachyon.android.shots

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Shader
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ApplicationProvider
import coil3.ImageLoader
import coil3.SingletonImageLoader
import coil3.asImage
import coil3.decode.DataSource
import coil3.intercept.Interceptor
import coil3.request.ImageResult
import coil3.request.SuccessResult
import com.github.takahirom.roborazzi.captureRoboImage
import dev.tachyon.android.data.Art
import dev.tachyon.android.data.Hero
import dev.tachyon.android.data.HomeData
import dev.tachyon.android.data.Load
import dev.tachyon.android.data.PlaySession
import dev.tachyon.android.data.Row as HomeRow
import dev.tachyon.android.data.TitleCard
import dev.tachyon.android.data.TitleDetail
import dev.tachyon.android.ui.*
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Serves a gradient bitmap for every image URL, so posters / backdrops render without a network. */
private class GradientInterceptor : Interceptor {
    private val palette = listOf(
        0xFF3B4CCA to 0xFFB06AB3, 0xFF0F2027 to 0xFF2C7A7B, 0xFF42275A to 0xFF734B6D, 0xFF8E2DE2 to 0xFF4A00E0,
        0xFFB24592 to 0xFFF15F79, 0xFF134E5E to 0xFF71B280, 0xFF232526 to 0xFF8E6E53, 0xFFC33764 to 0xFF1D2671,
    )

    override suspend fun intercept(chain: Interceptor.Chain): ImageResult {
        val url = chain.request.data.toString()
        val (a, b) = palette[(url.hashCode() and 0x7fffffff) % palette.size]
        val poster = url.contains("poster")
        val w = if (poster) 400 else 1280
        val h = if (poster) 600 else 720
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        val p = Paint().apply { shader = LinearGradient(0f, 0f, w.toFloat(), h.toFloat(), a.toInt(), b.toInt(), Shader.TileMode.CLAMP) }
        Canvas(bmp).drawRect(0f, 0f, w.toFloat(), h.toFloat(), p)
        return SuccessResult(image = bmp.asImage(), request = chain.request, dataSource = DataSource.MEMORY)
    }
}

private fun art(id: String, bg: String = "#1A1E2A") = Art(poster = "/img/$id/poster", backdrop = "/img/$id/backdrop", thumb = "/img/$id/thumb", bg = bg)

private fun card(id: String, title: String, kind: String = "movie", progress: Double? = null, badge: String? = null) =
    TitleCard(id = id, kind = kind, title = title, year = 2024, art = art(id), progress = progress, badge = badge, meta = "2024")

private fun episode(n: Int, title: String, season: Int = 1, watched: Boolean = false, pos: Long? = null) = TitleCard(
    id = "ep$season$n", kind = "episode", title = title, art = art("ep$season$n"), showId = "show1", showTitle = "Harbour Lights",
    seasonNumber = season, episodeNumber = n, code = "S${season}E$n", durationMs = 2_820_000, positionMs = pos, watched = watched, ready = true,
    overview = "A storm rolls in and the keeper has to decide who to trust.",
)

private val home = HomeData(
    hero = Hero(
        id = "show1", kind = "show", title = "Harbour Lights", badge = "new-episode", art = art("hero", "#10131C"),
        meta = "2024 · 3 seasons · Drama", label = "TV series",
        overview = "A retired lighthouse keeper returns to a fog-bound town where every resident has something to hide.",
        next = episode(4, "The Long Tide", season = 2, pos = 900_000),
    ),
    rows = listOf(
        HomeRow("cw", "Continue watching", "landscape", listOf(
            card("a1", "Midnight Express", progress = 0.4), card("a2", "Paper Moons", "episode", 0.7), card("a3", "The Cartographer", progress = 0.15), card("a4", "Static"),
        )),
        HomeRow("new", "Recently added", "poster", listOf(
            card("b1", "Salt & Iron", badge = "new-series"), card("b2", "Northern Lines"), card("b3", "Ghost Orchid", "show", badge = "returning"),
            card("b4", "Low Tide"), card("b5", "Parallel Hearts"), card("b6", "Quiet Machines"),
        )),
    ),
)

private val show = TitleDetail(
    id = "show1", kind = "show", title = "Harbour Lights", year = 2024, badge = "new-episode", art = art("show1"),
    overview = "A retired lighthouse keeper returns to a fog-bound town where every resident has something to hide. Old debts surface with the tide.",
    genres = listOf("Drama", "Mystery", "Thriller"), seasonCount = 3, episodeCount = 24, readyCount = 6, tags = listOf("4K", "Dolby Vision", "5.1"),
    next = episode(4, "The Long Tide", season = 2, pos = 900_000),
    seasons = listOf(card("s1", "Season 1", "season"), card("s2", "Season 2", "season"), card("s3", "Season 3", "season")),
    inWatchlist = true,
)

/** A category page as the design draws it: Crime, nine posters of many, three to ask for. */
private class FixedCategory(tvShows: Boolean = false) : CategoryState {
    override val page: Load<dev.tachyon.android.data.CategoryPage> = Load.Ok(dev.tachyon.android.data.CategoryPage(
        id = "crime", name = "Crime", description = "Gangsters, detectives and the people who cross them.",
        libraryCount = 96, requestCount = 41,
        narrow = listOf("Heists", "Mob", "Detective", "True crime", "Courtroom", "Noir").map { dev.tachyon.android.data.CategoryRef(it.lowercase(), it) },
        items = (1..24).map { card("c$it", "Crime title $it", if (it % 2 == 0) "show" else "movie") },
        nextCursor = "24",
        toRequest = (1..5).map { dev.tachyon.android.data.RequestSuggestion("movie", it.toLong(), "Wanted film $it", 2024, "/img/r$it/poster") },
    ))
    override val more = emptyList<TitleCard>()
    override val cursor: String? = "24"
    override val loadingMore = false
    override val kind = "all"
    override val chip: String? = null
    override val sort = "best"
    override val asked = emptySet<String>()
    override fun refresh() {}
    override fun pickKind(k: String) {}
    override fun pickChip(c: String?) {}
    override fun pickSort(s: String) {}
    override fun loadMore() {}
    override fun request(r: dev.tachyon.android.data.RequestSuggestion) {}
}

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], application = android.app.Application::class, qualifiers = "w412dp-h915dp-xxhdpi")
class ScreenshotTests {
    @get:Rule val rule = createComposeRule()

    @Before fun fakeImages() {
        SingletonImageLoader.setUnsafe(ImageLoader.Builder(ApplicationProvider.getApplicationContext()).components { add(GradientInterceptor()) }.build())
    }

    private fun shoot(name: String, tv: Boolean = false, content: @androidx.compose.runtime.Composable () -> Unit) {
        rule.setContent {
            CompositionLocalProvider(LocalMedia provides MediaCtx("https://tachyon.test", null), LocalTopInset provides (if (tv) 0.dp else 28.dp)) {
                TachyonTheme(Color(0xFF8AA9FF), tv) { AmbientScaffold(content) }
            }
        }
        // let Coil deliver images and the ambient crossfade finish
        repeat(12) { Thread.sleep(100); rule.mainClock.advanceTimeBy(250); rule.waitForIdle() }
        rule.onRoot().captureRoboImage("build/shots/$name.png")
    }

    private val noop = HomeActions({}, {}, {})
    private val phoneHeader: @androidx.compose.runtime.Composable () -> Unit = {
        Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp), horizontalArrangement = androidx.compose.foundation.layout.Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Logo(); Avatar("Joe", 40.dp)
        }
    }

    @Test @Config(qualifiers = "w390dp-h1560dp-xxhdpi") fun phoneCategory() = shoot("phone-category") {
        CategoryScreen(FixedCategory(), {}, {}) { _, _ -> }
    }

    @Test @Config(qualifiers = "w1440dp-h1600dp-tvdpi") fun tvCategory() = shoot("tv-category", tv = true) {
        CategoryScreen(FixedCategory(), {}, {}) { _, _ -> }
    }

    @Test fun phoneHome() = shoot("phone-home") { HomeContent(Load.Ok(home), {}, noop, phoneHeader) }

    @Test fun phoneBottomNav() = shoot("phone-bottom-nav") {
        Box(Modifier.fillMaxSize()) {
            HomeContent(Load.Ok(home), {}, noop, phoneHeader)
            val bar = listOf(TabItem("Home", "home", TIcons.Home, true), TabItem("Live TV", "live", TIcons.Live, false), TabItem("New & Hot", "newhot", TIcons.Hot, false), TabItem("My Stuff", "more", TIcons.Mine, false))
            FloatingTabBar(bar, false, {}, Modifier.align(Alignment.BottomCenter))
        }
    }

    @Test @Config(qualifiers = "w412dp-h1400dp-xxhdpi") fun phoneTitleShow() = shoot("phone-title-show") {
        val eps = (1..6).map { episode(it, listOf("Landfall", "Slack Water", "The Keeper's Ledger", "The Long Tide", "Red Light", "Undertow")[it - 1], season = 2, watched = it < 4, pos = if (it == 4) 900_000 else null) }
        TitleBody(
            show, Load.Ok(eps), "s2", true, false, null, { _, _ -> }, {}, {}, { _, _ -> }, {}, {}, {}, {}, {},
            download = { _, _, _, _, _, compact ->
                if (compact) dev.tachyon.android.ui.SmallPill("Download", false) {} else dev.tachyon.android.ui.TButton("Download", {})
            },
        )
    }

    @Test @Config(qualifiers = "w915dp-h412dp-xxhdpi") fun phonePlayerControls() = shoot("phone-player-controls") {
        val session = PlaySession(
            id = "ep24", title = episode(4, "The Long Tide", season = 2), url = "/stream/ep24", durationMs = 2_820_000,
            versions = emptyList(),
        )
        CompositionLocalProvider(LocalHaze provides null) {
            Box(Modifier.fillMaxSize().background(Brush.linearGradient(listOf(Color(0xFF0B0E14), Color(0xFF1B2433), Color(0xFF07080B))))) {
                PlayerControls(
                    tv = false, heading = "Harbour Lights", subheading = "S2E4 · The Long Tide", session = session,
                    castEnabled = true, casting = false, castName = null, hasPrevious = true, hasNext = true,
                    playing = true, position = 1_130_000, duration = 2_820_000, accent = LocalAccent.current, playFocus = FocusRequester(),
                    onBack = {}, onMenu = {}, onPrevious = {}, onSeekBy = {}, onSeekTo = {}, onTogglePlay = {}, onNext = {},
                )
            }
        }
    }

    @Test @Config(qualifiers = "w1440dp-h810dp-tvdpi") fun tvHome() = shoot("tv-home", tv = true) {
        val header: @androidx.compose.runtime.Composable () -> Unit = {
            Row(Modifier.padding(horizontal = 48.dp, vertical = 16.dp).fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) { Logo() }
        }
        HomeContent(Load.Ok(home), {}, noop, header)
    }
}
