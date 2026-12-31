package dev.tachyon.android.ui

import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.tachyon.android.BuildConfig
import dev.tachyon.android.data.DubLogic
import dev.tachyon.android.data.DubMixInfo
import dev.tachyon.android.data.ACCENTS
import dev.tachyon.android.data.Load
import dev.tachyon.android.data.Profile
import dev.tachyon.android.data.Settings
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester

@Composable
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
fun SettingsScreen(vm: SettingsVm, profiles: ProfileAdminVm, settings: Settings, plex: PlexVm? = null, youtube: YouTubeVm? = null, history: HistoryImportVm? = null, onEditTaste: () -> Unit = {}, onSwitchProfile: () -> Unit) {
    profiles.target?.let { p ->
        PinEntry(
            title = profiles.title, name = p.name, color = p.color, icon = p.icon, digits = profiles.digits, error = profiles.error,
            onDigit = profiles::digit, onBackspace = profiles::backspace, onSubmit = profiles::submit, onCancel = profiles::cancel, cancelLabel = "Cancel",
        )
        return
    }
    val tv = LocalIsTv.current
    val pad = if (tv) 48.dp else 20.dp
    val accent = LocalAccent.current
    var switchingServer by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
    if (switchingServer) ServerSwitchDialog(vm.store, settings) { switchingServer = false }
    profiles.ratingTarget?.let { p -> RatingDialog(p, profiles) }
    profiles.renameTarget?.let { p -> RenameDialog(p, profiles) }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(horizontal = pad, vertical = 16.dp), verticalArrangement = Arrangement.spacedBy(20.dp)) {
        item { Text("Settings", fontFamily = Display, fontWeight = FontWeight.Bold, fontSize = if (tv) 30.sp else 28.sp) }
        item {
            Group("Your taste") {
                Text("The genres, shows and movies this profile loves. Discover on the Search page is built from them, on every device.", color = TColors.Muted, fontSize = 13.sp)
                TButton("Change your picks", onEditTaste)
            }
        }
        if (plex != null) item {
            Group("Plex watch history") { PlexSettingsRows(plex, settings.profile?.name ?: "this profile") }
        }
        if (history != null) item {
            Group("Watch history from other services") { HistoryImportRows(history) }
        }
        if (youtube != null) item {
            Group("YouTube") { YouTubeSignInRows(youtube) }
        }
        item { Group("Email") { EmailSettingsRows(vm.email) } }
        if (!tv) item {
            Group("Sign in a TV") { PairPhoneRows(vm.pair, settings.serverUrl, settings.profile?.name ?: settings.user?.name ?: "you") }
        }
        item { Group("App updates") { UpdateSettingsRows(vm.updater) } }
        item {
            Group("Connection test") {
                Text("See how good your connection to Tachyon is. If you have watched something, it also tests the link from Tachyon to where that title is stored (a disk, a cloud drive or a debrid service) and tells you which one is the slow part.", color = TColors.Muted, fontSize = 13.sp)
                ConnectionTestRows(vm.connection, null, useLastPlayed = true)
            }
        }
        if (vm.discord != null) item {
            Group("Discord") {
                val d = vm.discord
                val code = vm.discordCode
                when {
                    d?.linked == true -> {
                        Text("Linked. When you report a problem on Discord, the Tachyon helper can see your devices, what you played and how it went, and your reports, so it doesn't have to ask.", color = TColors.Muted, fontSize = 13.sp)
                        TButton("Unlink Discord", vm::unlinkDiscord)
                    }
                    code != null -> {
                        Text(code.code, fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace, fontWeight = FontWeight.SemiBold, fontSize = if (tv) 44.sp else 34.sp, letterSpacing = 6.sp)
                        Text(code.hint.replace("CODE", code.code) + " The code works for ten minutes; this shows when it's linked.", color = TColors.Muted, fontSize = 13.sp)
                        TButton("Cancel", vm::cancelDiscordCode)
                    }
                    else -> {
                        Text("Link your Discord account so the Tachyon helper on Discord can look up your devices, plays and reports when you ask it for help. You can unlink any time.", color = TColors.Muted, fontSize = 13.sp)
                        TButton("Link Discord", vm::linkDiscord, primary = true)
                        vm.discordError?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
                    }
                }
            }
        }
        item {
            Group("Accent colour") {
                Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                    ACCENTS.forEach { a ->
                        val c = Color(a)
                        Box(
                            Modifier.size(if (tv) 44.dp else 44.dp).tvClickable(999f, tv) { vm.setAccent(a) }.clip(CircleShape).background(c),
                            contentAlignment = Alignment.Center,
                        ) { if (c == accent) Text("OK", color = TColors.Ground, fontWeight = FontWeight.Bold, fontSize = 12.sp) }
                    }
                }
            }
        }
        item {
            Group("Profiles") {
                // ask / carry on (this device) or open as a profile (every app on the account)
                val def = settings.profiles.firstOrNull { it.isDefault }
                val choice = def?.id ?: if (settings.askProfileOnLaunch) "ask" else "last"
                val canEdit = settings.profile?.maxRating == null
                Text("When Tachyon opens", fontWeight = FontWeight.SemiBold)
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TButton("Ask who's watching", { vm.opensIn("ask", def?.id) }, selected = choice == "ask", enabled = canEdit)
                    TButton("Last profile", { vm.opensIn("last", def?.id) }, selected = choice == "last", enabled = canEdit)
                    settings.profiles.forEach { p -> TButton("Open as ${p.name}", { vm.opensIn(p.id, def?.id) }, selected = choice == p.id, enabled = canEdit) }
                }
                Text(vm.profileMessage ?: "Open as a profile is for every app on this account; the other two are for this device.", color = TColors.Muted2, fontSize = 13.sp)
                ToggleRow(
                    "Grown-ups only",
                    "The kids' cartoons in this profile's history stop counting, and no children's titles are suggested here.",
                    vm.prefs?.noKids == true,
                ) { if (vm.prefs != null) vm.setNoKids(it) }
            }
        }
        item {
            Group("Hide categories") { HideCategoriesRows(vm, settings.profile?.name) }
        }
        item {
            Group("Playback") {
                ToggleRow("Even out volume", "Bring quiet titles up and loud ones down to a common level.", settings.evenOutVolume, vm::setEvenOutVolume)
                Text("Keep surround sound", fontWeight = FontWeight.SemiBold)
                Row(Modifier.fillMaxWidth().focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TButton("Automatic", { vm.setKeepSurround(null) }, selected = settings.keepSurround == null)
                    TButton("On", { vm.setKeepSurround(true) }, selected = settings.keepSurround == true)
                    TButton("Off", { vm.setKeepSurround(false) }, selected = settings.keepSurround == false)
                }
                Text(dev.tachyon.android.data.Capabilities.surroundNote(settings.keepSurround, vm.surroundOutput()), color = TColors.Muted2, fontSize = 13.sp)
                ToggleRow("Ask if I'm still watching", "After several episodes in a row start by themselves with no button pressed, wait for an answer instead of playing the next one.", settings.askStillWatching, vm::setAskStillWatching)
                if (settings.askStillWatching) {
                    Text("Ask after this many episodes in a row", fontWeight = FontWeight.SemiBold)
                    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        dev.tachyon.android.util.StillWatching.CHOICES.forEach { n -> TButton("$n", { vm.setStillWatchingEpisodes(n) }, selected = settings.stillWatchingEpisodes == n) }
                    }
                }
                if (!tv) ToggleRow("Show cast button", "Cast to a Chromecast from the player.", settings.showCast, vm::setShowCast)
            }
        }
        item {
            Group("Subtitles") {
                val p = vm.prefs
                val lang = p?.subtitleLanguage.orEmpty()
                Text("Subtitle language", fontWeight = FontWeight.SemiBold)
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    (listOf("" to "None") + SUBTITLE_LANGUAGES).forEach { (code, name) ->
                        TButton(name, { vm.setSubtitleLanguage(code) }, selected = lang == code, enabled = p != null)
                    }
                }
                ToggleRow(
                    "Always show subtitles",
                    if (lang.isEmpty()) "Pick a language first." else "On for everything in this language. When a file has none, Tachyon downloads them as it starts.",
                    p?.autoSubtitles == true,
                ) { if (lang.isNotEmpty()) vm.setAutoSubtitles(it) }
            }
        }
        if (vm.dubLanguages?.enabled == true && vm.dubLanguages?.languages?.isNotEmpty() == true) item {
            Group("AI dubbing") {
                val p = vm.prefs
                val dl = vm.dubLanguages!!
                val dub = p?.dubLanguage.orEmpty()
                Text("Dub into", fontWeight = FontWeight.SemiBold)
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TButton("Off", { vm.setDubLanguage("") }, selected = dub.isEmpty(), enabled = p != null)
                    dl.languages.forEach { l -> TButton(l.name.ifBlank { l.code }, { vm.setDubLanguage(l.code) }, selected = DubLogic.sameLanguage(dub, l.code), enabled = p != null) }
                }
                Text("How it sounds", fontWeight = FontWeight.SemiBold)
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).focusGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    val mixes = dl.mixes.ifEmpty { listOf(DubMixInfo(DubLogic.DUCK, "With the original sound underneath"), DubMixInfo(DubLogic.VOICE, "Voices only")) }
                    mixes.forEach { m -> TButton(m.name.ifBlank { m.id }, { vm.setDubMix(m.id) }, selected = (p?.dubMix ?: DubLogic.DUCK) == m.id, enabled = p != null && dub.isNotEmpty()) }
                }
                Text("The voices are made by AI while you watch, so the first seconds can take a moment. You can switch back to the original sound in the player's Audio panel.", color = TColors.Muted2, fontSize = 13.sp)
            }
        }
        item {
            Group("Downloads") {
                ToggleRow("Download on Wi-Fi only", "Offline downloads wait for Wi-Fi instead of using mobile data.", settings.downloadWifiOnly, vm::setDownloadWifiOnly)
            }
        }
        item {
            Group("Account") {
                Text("${settings.user?.name ?: "Signed in"}  ·  profile ${settings.profile?.name ?: "-"}", color = TColors.Muted2)
                Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    if (settings.profiles.size > 1) TButton("Switch profile", onSwitchProfile)
                    TButton("Switch server", { switchingServer = true })
                    TButton("Sign out", vm::signOut)
                }
            }
        }
        if (settings.profiles.isNotEmpty()) item {
            val skipCurrent = settings.user?.admin == true && settings.profile?.maxRating == null
            Group("Profiles") {
                profiles.message?.let { Text(it, color = LocalAccent.current, fontSize = 13.sp) }
                profiles.error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
                settings.profiles.forEach { p ->
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(p.name, fontWeight = FontWeight.SemiBold)
                        Text("PIN ${if (p.hasPin) "on" else "off"}  ·  Rating limit ${p.maxRating ?: "none"}", color = TColors.Muted2, fontSize = 13.sp)
                        FlowRow(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            if (p.hasPin) {
                                TButton("Change PIN", { profiles.startPin(p, PinAction.Change, skipCurrent) })
                                TButton("Remove PIN", { profiles.startPin(p, PinAction.Remove, skipCurrent) })
                            } else TButton("Set PIN", { profiles.startPin(p, PinAction.Set, skipCurrent) })
                            TButton("Rating limit", { profiles.chooseRating(p) })
                            // a profile with a rating limit renames only itself (the server refuses the rest)
                            if (settings.profile?.maxRating == null || p.id == settings.profile?.id) TButton("Edit profile", { profiles.startRename(p) })
                        }
                    }
                }
            }
        }
        item {
            Group("Server") {
                Text(settings.serverUrl.orEmpty(), color = TColors.Muted2)
                when (val s = vm.status) {
                    is Load.Loading -> Text("Checking...", color = TColors.Muted, fontSize = 13.sp)
                    is Load.Err -> Text(s.message, color = Color(0xFFFF8A80), fontSize = 13.sp)
                    is Load.Ok -> {
                        val v = s.value
                        Text("Version ${v.version}" + (v.medianStartMs?.let { "  ·  median start ${it} ms" } ?: ""), color = TColors.Muted, fontSize = 13.sp)
                        v.sources.forEach { src -> Text("${if (src.online) "Online" else "Offline"}  ${src.name}" + (src.latencyMs?.let { "  ${it} ms" } ?: ""), color = if (src.online) TColors.Muted2 else Color(0xFFFF8A80), fontSize = 13.sp) }
                    }
                }
                TButton("Add another server", vm::changeServer)
            }
        }
        item { Text("Tachyon for Android ${BuildConfig.VERSION_NAME}", color = TColors.Dim, fontSize = 12.sp) }
    }
}

@Composable
private fun RatingDialog(p: Profile, vm: ProfileAdminVm) {
    val tv = LocalIsTv.current
    val first = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
    TDialog("Rating limit for ${p.name}", vm::dismissRating) {
        ProfileAdminVm.RATINGS.forEach { r ->
            val on = r == p.maxRating
            Text(
                r ?: "No limit", fontSize = 15.sp,
                modifier = Modifier.fillMaxWidth().then(if (on) Modifier.focusRequester(first) else Modifier)
                    .tvClickable(10f, tv) { vm.setRating(p, r) }
                    .clip(RoundedCornerShape(10.dp)).background(if (on) LocalAccent.current.copy(alpha = 0.2f) else TColors.Fill).padding(12.dp),
            )
        }
        TButton("Cancel", vm::dismissRating)
    }
}

@Composable
private fun RenameDialog(p: Profile, vm: ProfileAdminVm) {
    TDialog("Edit profile", vm::dismissRename) {
        Text("Only the profile changes, not how you sign in.", color = TColors.Muted, fontSize = 13.sp)
        TTextField(
            vm.renameText, vm::editRename, "Name",
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { vm.saveRename() }),
        )
        ProfileLookPickers(vm.renameText, vm.renameColor, vm.renameIcon, vm::pickColor, vm::pickIcon)
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            TButton("Save", vm::saveRename, primary = true, enabled = vm.canRename)
            TButton("Cancel", vm::dismissRename)
        }
    }
}

@Composable
private fun Group(title: String, content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier.fillMaxWidth().widthIn(max = 640.dp).clip(RoundedCornerShape(16.dp)).background(TColors.Surface).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(title, style = androidx.compose.material3.MaterialTheme.typography.titleMedium)
        content()
    }
}

@Composable
private fun ToggleRow(label: String, hint: String, on: Boolean, set: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().focusGroup(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(label, fontWeight = FontWeight.SemiBold)
            Text(hint, color = TColors.Muted2, fontSize = 13.sp)
        }
        Spacer(Modifier.width(12.dp))
        TButton(if (on) "On" else "Off", { set(!on) }, selected = on)
    }
}

private val SUBTITLE_LANGUAGES = listOf(
    "en" to "English", "es" to "Spanish", "fr" to "French", "de" to "German", "it" to "Italian", "pt" to "Portuguese",
    "nl" to "Dutch", "sv" to "Swedish", "ru" to "Russian", "ja" to "Japanese", "ko" to "Korean", "zh" to "Chinese",
)
