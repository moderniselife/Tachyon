package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.NavHostController
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.Library
import dev.tachyon.android.data.Load
import dev.tachyon.android.data.Settings
import dev.tachyon.android.data.TitleCard
import kotlinx.coroutines.launch

@Composable
fun TachyonRoot(app: AppContainer) {
    val settings by app.settings.collectAsState()
    val s = settings
    val accent = Color(s?.accent ?: 0xFF7C9CFF)
    TachyonTheme(accent, app.isTv) {
        CompositionLocalProvider(LocalMedia provides MediaCtx(s?.serverUrl.orEmpty(), s?.token)) {
            Box(Modifier.fillMaxSize().background(TColors.Ground).safeDrawingPaddingIfPhone()) {
                when {
                    s == null -> Spinner()
                    s.serverUrl.isNullOrBlank() -> {
                        val vm: ConnectVm = viewModel(factory = VmFactory { ConnectVm(app) })
                        ConnectScreen(vm) { }
                    }
                    s.token.isNullOrBlank() -> {
                        val vm: AuthVm = viewModel(key = s.serverUrl, factory = VmFactory { AuthVm(app) })
                        val scope = rememberCoroutineScope()
                        LoginScreen(vm, s.serverUrl) { scope.launch { app.store.clearServer() } }
                    }
                    s.profileId == null && s.profiles.size > 1 -> {
                        val scope = rememberCoroutineScope()
                        ProfilePicker(s, onPick = { p -> scope.launch { app.store.setProfile(p.id) } })
                    }
                    else -> MainNav(app, s)
                }
            }
        }
    }
}

@Composable
private fun Modifier.safeDrawingPaddingIfPhone(): Modifier = if (LocalIsTv.current) this else this.windowInsetsPadding(WindowInsets.safeDrawing)

private object Routes {
    const val HOME = "home"
    const val SEARCH = "search"
    const val SETTINGS = "settings"
    const val PROFILES = "profiles"
    const val LIBRARY = "library/{id}"
    const val TITLE = "title/{id}"
    const val PLAYER = "player/{id}"
    fun library(id: String) = "library/$id"
    fun title(id: String) = "title/$id"
    fun player(id: String) = "player/$id"
}

@Composable
private fun MainNav(app: AppContainer, settings: Settings) {
    val nav = rememberNavController()
    val tv = LocalIsTv.current
    // Everything is keyed to the active profile so lists and progress reload when it changes.
    key(settings.profileId) {
        val libsVm: LibrariesVm = viewModel(key = "libs-${settings.profileId}", factory = VmFactory { LibrariesVm(app) })
        val libs = (libsVm.state as? Load.Ok)?.value.orEmpty()
        val me: ProfilesVm = viewModel(factory = VmFactory { ProfilesVm(app) })
        LaunchedEffect(settings.token) { me.refresh() }

        val open: (TitleCard) -> Unit = { c ->
            if (c.isEpisode && c.playable) nav.navigate(Routes.player(c.id)) else nav.navigate(Routes.title(c.id))
        }
        NavHost(nav, startDestination = Routes.HOME, modifier = Modifier.fillMaxSize()) {
            composable(Routes.HOME) {
                val vm: HomeVm = viewModel(factory = VmFactory { HomeVm(app) })
                var first by remember { mutableStateOf(true) }
                LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { if (first) first = false else vm.refresh() }
                Shell(Routes.HOME, nav, libs, settings) { header ->
                    HomeScreen(vm, HomeActions({ nav.navigate(Routes.player(it)) }, open, { nav.navigate(Routes.title(it)) }), header)
                }
            }
            composable(Routes.LIBRARY, listOf(navArgument("id") { type = NavType.StringType })) { e ->
                val id = e.arguments?.getString("id").orEmpty()
                val vm: LibraryVm = viewModel(key = "lib-$id", factory = VmFactory { LibraryVm(app, id) })
                Shell(Routes.library(id), nav, libs, settings) { _ ->
                    LibraryScreen(vm, libs, id, onSwitch = { nav.navigate(Routes.library(it)) { popUpTo(Routes.HOME) } }, onOpen = open)
                }
            }
            composable(Routes.SEARCH) {
                val vm: SearchVm = viewModel(factory = VmFactory { SearchVm(app) })
                Shell(Routes.SEARCH, nav, libs, settings) { _ -> SearchScreen(vm, open) }
            }
            composable(Routes.SETTINGS) {
                val vm: SettingsVm = viewModel(factory = VmFactory { SettingsVm(app) })
                Shell(Routes.SETTINGS, nav, libs, settings) { _ -> SettingsScreen(vm, settings) { nav.navigate(Routes.PROFILES) } }
            }
            composable(Routes.PROFILES) {
                val vm: SettingsVm = viewModel(factory = VmFactory { SettingsVm(app) })
                ProfilePicker(settings, onPick = { p -> vm.selectProfile(p.id) }, onCancel = { nav.popBackStack() })
            }
            composable(Routes.TITLE, listOf(navArgument("id") { type = NavType.StringType })) { e ->
                val id = e.arguments?.getString("id").orEmpty()
                val vm: TitleVm = viewModel(key = "title-$id", factory = VmFactory { TitleVm(app, id) })
                var first by remember { mutableStateOf(true) }
                LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { if (first) first = false else vm.refresh() }
                TitleScreen(vm, onPlay = { nav.navigate(Routes.player(it)) }, onBack = { nav.popBackStack() })
            }
            composable(Routes.PLAYER, listOf(navArgument("id") { type = NavType.StringType })) { e ->
                val id = e.arguments?.getString("id").orEmpty()
                val vm: PlayerVm = viewModel(key = "play-$id", factory = VmFactory { PlayerVm(app, id) })
                PlayerScreen(vm, onExit = { nav.popBackStack() })
            }
        }
    }
}

private data class NavItem(val label: String, val route: String, val match: (String) -> Boolean)

/** Phone: bottom navigation. TV: top navigation. */
@Composable
private fun Shell(
    current: String,
    nav: NavHostController,
    libs: List<Library>,
    settings: Settings,
    content: @Composable (header: @Composable () -> Unit) -> Unit,
) {
    val tv = LocalIsTv.current
    val firstLib = libs.firstOrNull()
    fun go(route: String) {
        if (route == current) return
        nav.navigate(route) { popUpTo(Routes.HOME) { saveState = false }; launchSingleTop = true }
    }
    if (tv) {
        val items = buildList {
            add(NavItem("Home", Routes.HOME) { it == Routes.HOME })
            libs.forEach { l -> add(NavItem(l.name, Routes.library(l.id)) { r -> r == Routes.library(l.id) }) }
            add(NavItem("Search", Routes.SEARCH) { it == Routes.SEARCH })
            add(NavItem("Settings", Routes.SETTINGS) { it == Routes.SETTINGS })
        }
        Column(Modifier.fillMaxSize()) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 48.dp, vertical = 14.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(28.dp)) {
                Logo()
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    items.forEach { it2 ->
                        val sel = it2.match(current)
                        Text(
                            it2.label, color = if (sel) TColors.Text else TColors.Muted, fontWeight = FontWeight.Medium, fontSize = 15.sp,
                            modifier = Modifier.tvClickable(10f, true) { go(it2.route) }.padding(horizontal = 12.dp, vertical = 6.dp)
                                .then(if (sel) Modifier.background(LocalAccent.current.copy(alpha = 0.18f), RoundedCornerShape(8.dp)).padding(horizontal = 2.dp) else Modifier),
                        )
                    }
                }
                Spacer(Modifier.weight(1f))
                Avatar(settings.profile?.name ?: settings.user?.name ?: "?", 34.dp, Modifier.tvClickable(999f, true) { nav.navigate(Routes.PROFILES) })
            }
            Box(Modifier.weight(1f)) { content { } }
        }
    } else {
        Column(Modifier.fillMaxSize()) {
            Box(Modifier.weight(1f)) {
                content {
                    Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                        Logo()
                        Avatar(settings.profile?.name ?: settings.user?.name ?: "?", 40.dp, Modifier.tvClickable(999f, false) { nav.navigate(Routes.PROFILES) })
                    }
                }
            }
            val accent = LocalAccent.current
            Row(Modifier.fillMaxWidth().background(TColors.Surface3).padding(horizontal = 12.dp, vertical = 8.dp), horizontalArrangement = Arrangement.SpaceAround) {
                listOf(
                    Triple("Home", Routes.HOME, current == Routes.HOME),
                    Triple("Library", firstLib?.let { Routes.library(it.id) } ?: Routes.HOME, current.startsWith("library/")),
                    Triple("Search", Routes.SEARCH, current == Routes.SEARCH),
                    Triple("Settings", Routes.SETTINGS, current == Routes.SETTINGS),
                ).forEach { (label, route, sel) ->
                    val color = if (sel) accent else TColors.Dim
                    Column(
                        Modifier.width(72.dp).tvClickable(10f, false) { go(route) }.padding(vertical = 4.dp),
                        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Box(Modifier.size(22.dp).clip(RoundedCornerShape(7.dp)).background(if (sel) accent.copy(alpha = 0.25f) else Color.Transparent).border2(color))
                        Text(label, color = color, fontSize = 11.sp, fontWeight = FontWeight.Medium)
                    }
                }
            }
        }
    }
}

private fun Modifier.border2(color: Color): Modifier = this.border(2.dp, color, RoundedCornerShape(7.dp))
