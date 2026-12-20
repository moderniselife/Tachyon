package dev.tachyon.android.ui

import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.foundation.layout.heightIn
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.foundation.border
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.tachyon.android.data.Profile
import dev.tachyon.android.data.Settings
import dev.tachyon.android.util.Urls
import kotlinx.coroutines.launch

@Composable
fun Logo(modifier: Modifier = Modifier) {
    val accent = LocalAccent.current
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        androidx.compose.foundation.Canvas(Modifier.size(26.dp)) {
            val s = size.width / 34f
            drawCircle(accent, radius = 7 * s, center = androidx.compose.ui.geometry.Offset(24 * s, 17 * s))
            for ((y, x0) in listOf(17f to 2f, 11f to 6f, 23f to 6f)) {
                drawLine(accent, androidx.compose.ui.geometry.Offset(x0 * s, y * s), androidx.compose.ui.geometry.Offset(16 * s, y * s), strokeWidth = 2 * s, cap = androidx.compose.ui.graphics.StrokeCap.Round)
            }
        }
        Text("Tachyon", fontFamily = Display, fontWeight = FontWeight.SemiBold, fontSize = 18.sp, letterSpacing = (-0.4).sp, color = TColors.Text)
    }
}

/** The library's posters behind the sign-in screens: staggered columns, each with different posters.
 *  Blurred behind a card on TVs and tablets; sharp across the top on a phone. */
@Composable
fun PosterWall(posters: List<String>, blurred: Boolean, modifier: Modifier = Modifier) {
    val columns = if (blurred) 9 else 5
    val gap = if (blurred) 18.dp else 10.dp
    Row(
        modifier.then(if (blurred) Modifier.blur(26.dp).alpha(0.6f) else Modifier).padding(horizontal = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(gap),
    ) {
        for (c in 0 until columns) {
            Column(Modifier.weight(1f).offset(y = if (c % 2 == 0) (-60).dp else 20.dp), verticalArrangement = Arrangement.spacedBy(gap)) {
                for (r in 0 until 4) {
                    val url = if (posters.isEmpty()) null else posters[(c * 4 + r) * 7 % posters.size]
                    Box(Modifier.fillMaxWidth().aspectRatio(2f / 3f).clip(RoundedCornerShape(if (blurred) 14.dp else 10.dp)).background(Color(0x0DFFFFFF))) {
                        if (url != null) coil3.compose.AsyncImage(model = url, contentDescription = null, contentScale = androidx.compose.ui.layout.ContentScale.Crop, modifier = Modifier.matchParentSize())
                    }
                }
            }
        }
    }
}

/** A sign-in or setup screen: posters across the top and the form under them on a phone; on a TV
 *  or tablet the posters fill the screen, blurred, behind one glass card. */
@Composable
private fun CenteredForm(posters: List<String> = emptyList(), twoColumns: Boolean = false, content: @Composable ColumnScope.() -> Unit) {
    val tv = LocalIsTv.current
    val wide = tv || androidx.compose.ui.platform.LocalConfiguration.current.screenWidthDp >= 600
    Box(Modifier.fillMaxSize().background(TColors.Ground).imePadding(), contentAlignment = if (wide) Alignment.Center else Alignment.BottomCenter) {
        if (wide) {
            PosterWall(posters, blurred = true, Modifier.fillMaxSize())
            Box(Modifier.fillMaxSize().background(androidx.compose.ui.graphics.Brush.radialGradient(listOf(Color(0x5905060A), Color(0xDB05060A)), radius = 1600f)))
        } else {
            Box(Modifier.fillMaxSize()) {
                PosterWall(posters, blurred = false, Modifier.fillMaxWidth().height(440.dp).clipToBounds())
                Box(Modifier.fillMaxSize().background(androidx.compose.ui.graphics.Brush.verticalGradient(0f to Color(0x3305060A), 0.32f to Color(0x9905060A), 0.55f to TColors.Ground)))
            }
        }
        Column(
            Modifier.widthIn(max = if (tv && twoColumns) 880.dp else if (tv) 520.dp else if (wide) 440.dp else 560.dp).fillMaxWidth()
                .then(if (wide) Modifier.clip(RoundedCornerShape(32.dp)).background(Color(0xD905060A)).border(1.dp, Color(0x1FFFFFFF), RoundedCornerShape(32.dp)).padding(16.dp) else Modifier)
                .verticalScroll(rememberScrollState()).padding(horizontal = 24.dp, vertical = 24.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
            content = content,
        )
    }
}

/** An error under a form: a red-tinted box that wraps onto as many lines as it needs. */
@Composable
private fun ErrorBox(message: String) {
    Text(
        message, color = Color(0xFFFFD2CE), fontSize = 14.sp, lineHeight = 21.sp,
        modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(Color(0x1FFF453A))
            .border(1.dp, Color(0x59FF453A), RoundedCornerShape(16.dp)).padding(horizontal = 14.dp, vertical = 12.dp),
    )
}



@Composable
fun ConnectScreen(vm: ConnectVm, saved: List<dev.tachyon.android.data.SavedServer> = emptyList(), onUse: (String) -> Unit = {}, onConnected: () -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
    CenteredForm {
        Logo()
        Spacer(Modifier.height(8.dp))
        Text("Connect to your server", style = MaterialTheme.typography.headlineMedium)
        if (saved.isNotEmpty()) {
            Text("Your servers", color = TColors.Muted, fontSize = 15.sp)
            saved.forEach { s ->
                Column(
                    Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(TColors.Fill1)
                        .tvClickable(14f, LocalIsTv.current) { onUse(s.url) }
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                ) {
                    Text(serverLabel(s.url), color = TColors.Text, fontSize = 17.sp, fontWeight = FontWeight.SemiBold)
                    Text(if (s.signedIn) "Signed in" else "Not signed in", color = TColors.Muted, fontSize = 13.sp)
                }
            }
        }
        if (vm.found.isNotEmpty() || vm.scanning) {
            Text(if (vm.found.isEmpty()) "Looking for servers on your network..." else "Servers on your network", color = TColors.Muted, fontSize = 15.sp)
            vm.found.forEach { s ->
                Column(
                    Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(TColors.Fill1)
                        .tvClickable(14f, LocalIsTv.current) { if (!vm.checking) vm.connectTo(s, onConnected) }
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                ) {
                    Text(s.name, color = TColors.Text, fontSize = 17.sp, fontWeight = FontWeight.SemiBold)
                    Text(s.url.removePrefix("http://"), color = TColors.Muted, fontSize = 13.sp)
                }
            }
        }
        Text("Or type the address you open Tachyon at in a browser. A bare address like 192.168.1.20 uses port ${Urls.DEFAULT_PORT}.", color = TColors.Muted, fontSize = 15.sp)
        TTextField(
            vm.input, { vm.input = it; vm.error = null }, "Server address",
            Modifier.focusRequester(focus),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
            keyboardActions = KeyboardActions(onGo = { vm.connect(onConnected) }),
        )
        Text("e.g. 192.168.1.20 or http://tachyon.local:${Urls.DEFAULT_PORT}", color = TColors.Dim, fontSize = 12.sp)
        vm.error?.let { ErrorBox(it) }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            TButton(if (vm.checking) "Connecting..." else "Connect", { vm.connect(onConnected) }, primary = true, enabled = !vm.checking)
            TButton(if (vm.scanning) "Looking..." else "Search again", { vm.scan() }, enabled = !vm.scanning)
        }
        if (!vm.scanning && vm.found.isEmpty()) Text("No server found on this network. Type its address above.", color = TColors.Dim, fontSize = 12.sp)
        // Someone sent an invite link and the app was installed from it: offer it. The clipboard is read only after the tap
        // (so Android and iOS show their "pasted" notice only then).
        val context = androidx.compose.ui.platform.LocalContext.current
        var noInvite by remember { mutableStateOf(false) }
        Text("Got an invite link?", color = TColors.Muted, fontSize = 13.sp)
        TButton("Use the invite you copied", {
            val clip = (context.getSystemService(android.content.Context.CLIPBOARD_SERVICE) as? android.content.ClipboardManager)
                ?.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(context)?.toString()
            val invite = dev.tachyon.android.data.InviteLink.parse(clip)
            if (invite != null) dev.tachyon.android.data.PendingInvite.invite = invite else noInvite = true
        })
        if (noInvite) Text("There's no Tachyon invite on the clipboard. Open the link you were sent, or copy it first.", color = TColors.Dim, fontSize = 12.sp)
    }
}

/** The screen an invite link opens: pick a username and password, and the account is made on the inviting server. */
@Composable
fun JoinScreen(vm: JoinVm, signedInTo: String?, onCancel: () -> Unit, onJoined: () -> Unit) {
    var user by remember { mutableStateOf("") }
    var pass by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    LaunchedEffect(vm.usable) { runCatching { focus.requestFocus() } }
    CenteredForm {
        Logo()
        Spacer(Modifier.height(8.dp))
        Text("Join ${vm.serverName}", style = MaterialTheme.typography.headlineMedium)
        Text("Pick a username and password for your account on this server.", color = TColors.Muted, fontSize = 15.sp)
        Text("Server: ${vm.invite.address}", color = TColors.Muted, fontSize = 12.sp)
        if (signedInTo != null) {
            Text("You are signed in to $signedInTo on this device. It stays in your list of servers; you can switch back any time.", color = TColors.Muted, fontSize = 14.sp)
        }
        if (vm.usable != false) {
            TTextField(user, { user = it }, "Username", Modifier.focusRequester(focus), keyboardOptions = KeyboardOptions(imeAction = ImeAction.Next))
            TTextField(pass, { pass = it }, "Password", password = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Go),
                keyboardActions = KeyboardActions(onGo = { vm.join(user, pass, onJoined) }))
        }
        vm.error?.let { ErrorBox(it) }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            if (vm.usable != false) TButton(if (vm.busy) "Please wait..." else "Join", { vm.join(user, pass, onJoined) }, primary = true, enabled = !vm.busy && vm.usable != null)
            TButton("Cancel", onCancel)
        }
    }
}

@Composable
fun LoginScreen(vm: AuthVm, server: String, app: dev.tachyon.android.AppContainer, onChangeServer: () -> Unit) {
    val posters by produceState(emptyList<String>(), server) { value = vm.backdrop(server) }
    var user by remember { mutableStateOf("") }
    var pass by remember { mutableStateOf("") }
    var code by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    LaunchedEffect(vm.needsSetup) { runCatching { focus.requestFocus() } }
    val setup = vm.needsSetup == true
    val tv = LocalIsTv.current
    // On a TV the sign-in by phone or email sits beside the form: below it, the code would run off the screen and nothing there takes focus.
    val sideBySide = tv && !setup
    val extras: @Composable ColumnScope.() -> Unit = {
        val pairVm: PairTvVm = androidx.lifecycle.viewmodel.compose.viewModel(key = "pair-$server", factory = VmFactory { PairTvVm(app, server) })
        EmailLinkPanel(app, server, if (tv) pairVm.code else null)
        PairTvPanel(app, server)
        if (tv) RelayQr(app, server, pairVm.code)
    }
    val form: @Composable ColumnScope.() -> Unit = {
        Logo()
        Spacer(Modifier.height(8.dp))
        Text(if (setup) "Create your account" else "Sign in", style = MaterialTheme.typography.headlineMedium)
        Text(
            if (setup) "First run: this becomes the admin account for $server." else "to " + server.removePrefix("http://").removePrefix("https://"),
            color = TColors.Muted, fontSize = 14.sp,
        )
        TTextField(user, { user = it; vm.needsCode = false; code = "" }, "Username", Modifier.focusRequester(focus),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Next))
        TTextField(pass, { pass = it }, "Password", password = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = if (vm.needsCode) ImeAction.Next else ImeAction.Go),
            keyboardActions = KeyboardActions(onGo = { vm.submit(user, pass, code) }))
        if (vm.needsCode && !setup) {
            Text("Enter the code from your authenticator app, or one of your recovery codes.", color = TColors.Muted, fontSize = 14.sp)
            TTextField(code, { code = it }, "Code",
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Ascii, imeAction = ImeAction.Go),
                keyboardActions = KeyboardActions(onGo = { vm.submit(user, pass, code) }))
        }
        vm.error?.let { ErrorBox(it) }
        if (!setup) Text("Forgot your password? The person who runs this server can reset it from Settings.", color = TColors.Muted, fontSize = 13.sp)
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            TButton(if (vm.busy) "Please wait..." else if (setup) "Create account" else "Sign in", { vm.submit(user, pass, code) }, primary = true, enabled = !vm.busy && vm.needsSetup != null)
            TButton("Change server", onChangeServer)
        }
    }
    CenteredForm(posters, twoColumns = sideBySide) {
        if (sideBySide) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(40.dp)) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(14.dp), content = form)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(14.dp), horizontalAlignment = Alignment.CenterHorizontally, content = extras)
            }
        } else {
            form()
            if (!setup) extras()
        }
    }
}

@Composable
fun ProfileGate(app: dev.tachyon.android.AppContainer, settings: Settings, onCancel: (() -> Unit)? = null, onDone: () -> Unit = {}) {
    val vm: PinVm = androidx.lifecycle.viewmodel.compose.viewModel(
        factory = VmFactory { PinVm({ id, pin -> app.api.selectProfile(id, pin) }, { res, p -> app.store.setProfileSession(res, p.id) }) },
    )
    LaunchedEffect(vm.done) { if (vm.done) onDone() }
    val scope = rememberCoroutineScope()
    var addError by remember { mutableStateOf<String?>(null) }
    var switching by remember { mutableStateOf(false) }
    if (switching) ServerSwitchDialog(app.store, settings) { switching = false }
    // the profile this device's session already belongs to carries on without its PIN again
    val pick: (Profile) -> Unit = { p -> if (p.id == settings.profileId) onDone() else vm.pick(p) }
    if (vm.target?.hasPin == true) PinPad(vm) else ProfilePicker(
        settings, onPick = pick, onCancel = onCancel, error = vm.error ?: addError, busy = vm.busy,
        onSwitchServer = { switching = true },
        onDefault = { id ->
            scope.launch {
                addError = null
                val current = settings.profiles.firstOrNull { it.isDefault }?.id
                runCatching {
                    if (id != null) app.api.setDefaultProfile(id, true) else current?.let { app.api.setDefaultProfile(it, false) }
                }.onSuccess { res -> res?.let { app.store.refreshAccount(it) } }
                    .onFailure { addError = it.message ?: "Couldn't save that." }
            }
        },
        onRename = { p, name, color, icon ->
            scope.launch {
                addError = null
                runCatching { app.api.editProfile(p.id, name, color, icon) }
                    .onSuccess { res -> app.store.refreshAccount(res) }
                    .onFailure { addError = it.message ?: "Couldn't rename the profile." }
            }
        },
        onAdd = { name, rating ->
            scope.launch {
                addError = null
                runCatching { app.api.createProfile(name.trim(), rating) }
                    .onSuccess { res ->
                        app.store.refreshAccount(res)
                        res.profiles.firstOrNull { it.name == name.trim() }?.let { vm.pick(it) }
                    }
                    .onFailure { addError = it.message ?: "Couldn't add the profile." }
            }
        },
    )
}

@Composable
fun ProfilePicker(settings: Settings, onPick: (Profile) -> Unit, onCancel: (() -> Unit)? = null, error: String? = null, busy: Boolean = false, onAdd: ((String, String?) -> Unit)? = null, onDefault: ((String?) -> Unit)? = null, onRename: ((Profile, String?, String?, String?) -> Unit)? = null, onSwitchServer: (() -> Unit)? = null) {
    val tv = LocalIsTv.current
    var adding by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf<Profile?>(null) }
    var renameText by remember { mutableStateOf("") }
    var renameColor by remember { mutableStateOf("") }
    var renameIcon by remember { mutableStateOf("") }
    fun saveRename(target: Profile) {
        renaming = null
        val name = renameText.trim()
        onRename?.invoke(target, name.takeIf { it != target.name }, renameColor.takeIf { it != (target.color ?: "") }, renameIcon.takeIf { it != (target.icon ?: "") })
    }
    renaming?.let { target ->
        TDialog("Edit profile", onDismiss = { renaming = null }) {
            Text("Only the profile changes, not how you sign in.", color = TColors.Muted, fontSize = 13.sp)
            TTextField(
                renameText, { renameText = it.take(40) }, "Name",
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { if (renameText.isNotBlank()) saveRename(target) }),
            )
            ProfileLookPickers(renameText, renameColor, renameIcon, { renameColor = it }, { renameIcon = it })
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TButton("Save", { saveRename(target) }, primary = true, enabled = renameText.isNotBlank() && (renameText.trim() != target.name || renameColor != (target.color ?: "") || renameIcon != (target.icon ?: "")))
                TButton("Cancel", { renaming = null })
            }
        }
    }
    var newName by remember { mutableStateOf("") }
    var rating by remember { mutableStateOf<String?>(null) }
    if (adding && onAdd != null) {
        TDialog("New profile", onDismiss = { adding = false }) {
            Text("Each profile has its own Continue watching, watchlist and recommendations.", color = TColors.Muted, fontSize = 13.sp)
            TTextField(
                newName, { newName = it.take(40) }, "Name",
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { if (newName.isNotBlank()) { adding = false; onAdd(newName, rating) } }),
            )
            Text("Who's it for?", color = TColors.Text, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
            AUDIENCES.chunked(2).forEach { row ->
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    row.forEach { a ->
                        val on = rating == a.rating
                        Column(
                            Modifier.weight(1f).heightIn(min = 56.dp).clip(RoundedCornerShape(12.dp)).background(TColors.Fill1)
                                .border(if (on) 2.dp else 1.dp, if (on) TColors.Text else TColors.Line, RoundedCornerShape(12.dp))
                                .tvClickable(12f, tv) { rating = a.rating }
                                .semantics { selected = on }
                                .padding(horizontal = 12.dp, vertical = 8.dp),
                            verticalArrangement = Arrangement.Center,
                        ) {
                            Text(a.label, color = TColors.Text, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
                            Text(a.hint, color = TColors.Ink2, fontSize = 12.5.sp)
                        }
                    }
                }
            }
            rating?.let { Text("Anything rated above $it is hidden on this profile, on every device. Change it later in Settings.", color = TColors.Muted, fontSize = 12.5.sp) }
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TButton("Add", { adding = false; onAdd(newName, rating) }, primary = true, enabled = newName.isNotBlank())
                TButton("Cancel", { adding = false })
            }
        }
    }
    val first = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(24.dp)) {
            Logo()
            Text("Who's watching?", style = MaterialTheme.typography.headlineMedium, fontSize = if (tv) 26.sp else 22.sp)
            LazyRow(horizontalArrangement = Arrangement.spacedBy(24.dp), contentPadding = PaddingValues(horizontal = 32.dp, vertical = 12.dp)) {
                items(settings.profiles.size) { i ->
                    val p = settings.profiles[i]
                    Column(
                        Modifier.then(if (i == 0) Modifier.focusRequester(first) else Modifier).tvClickable(16f, tv) { if (!busy) onPick(p) }.padding(8.dp),
                        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Avatar(p.name, if (tv) 72.dp else 80.dp, color = dev.tachyon.android.util.Format.parseColor(p.color, TColors.Surface2), icon = p.icon)
                        Text(p.name, fontSize = 15.sp, fontWeight = FontWeight.Medium)
                        if (p.hasPin) Text("PIN", color = TColors.Dim, fontSize = 11.sp)
                        if (p.isDefault) Text("Opens first", color = TColors.Ink2, fontSize = 11.sp)
                    }
                }
                if (onAdd != null) item {
                    Column(
                        Modifier.tvClickable(16f, tv) { if (!busy) { newName = ""; rating = null; adding = true } }.padding(8.dp),
                        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Box(Modifier.size(if (tv) 72.dp else 80.dp).clip(CircleShape).background(TColors.Surface2), contentAlignment = Alignment.Center) {
                            Text("+", fontSize = 34.sp, fontWeight = FontWeight.Light, color = TColors.Text)
                        }
                        Text("Add profile", fontSize = 15.sp, fontWeight = FontWeight.Medium, color = TColors.Ink2)
                    }
                }
            }
            if (onRename != null && settings.profiles.isNotEmpty()) {
                Text("Edit profile", color = TColors.Ink2, fontSize = 13.sp)
                LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(horizontal = 32.dp)) {
                    items(settings.profiles.size) { i ->
                        val p = settings.profiles[i]
                        TButton(p.name, { renameText = p.name; renameColor = p.color ?: ""; renameIcon = p.icon ?: ""; renaming = p }, enabled = !busy)
                    }
                }
            }
            // "When Tachyon opens": ask, or always open as one profile (every app on the account)
            if (onDefault != null && settings.profiles.size > 1) {
                val def = settings.profiles.firstOrNull { it.isDefault }?.id
                Text("When Tachyon opens", color = TColors.Ink2, fontSize = 13.sp)
                LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(horizontal = 32.dp)) {
                    item { TButton("Ask who's watching", { onDefault(null) }, selected = def == null, enabled = !busy) }
                    items(settings.profiles.size) { i ->
                        val p = settings.profiles[i]
                        TButton("Always ${p.name}", { onDefault(p.id) }, selected = def == p.id, enabled = !busy)
                    }
                }
            }
            error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 14.sp) }
            if (onSwitchServer != null) TButton("Switch server", onSwitchServer)
            if (onCancel != null) TButton("Cancel", onCancel)
        }
    }
}

/** PIN entry for a protected profile: touch keypad, D-pad focusable keys, and hardware number keys. */
@Composable
fun PinPad(vm: PinVm) {
    val p = vm.target ?: return
    PinEntry(
        title = "Enter PIN for ${p.name}", name = p.name, color = p.color, icon = p.icon, digits = vm.digits, error = vm.error,
        onDigit = vm::digit, onBackspace = vm::backspace, onSubmit = vm::submit, onCancel = vm::cancel,
    )
}

/** The shared keypad: used to unlock a profile and to set, change or remove its PIN in Settings. */
@Composable
fun PinEntry(
    title: String,
    name: String,
    color: String?,
    icon: String? = null,
    digits: String,
    error: String?,
    onDigit: (Char) -> Unit,
    onBackspace: () -> Unit,
    onSubmit: () -> Unit,
    onCancel: () -> Unit,
    cancelLabel: String = "Back",
) {
    val tv = LocalIsTv.current
    val accent = LocalAccent.current
    val first = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
    BackHandler { onCancel() }
    Box(
        Modifier.fillMaxSize().onPreviewKeyEvent { e ->
            if (e.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
            val k = e.nativeKeyEvent.keyCode
            when {
                k in android.view.KeyEvent.KEYCODE_0..android.view.KeyEvent.KEYCODE_9 -> { onDigit('0' + (k - android.view.KeyEvent.KEYCODE_0)); true }
                k in android.view.KeyEvent.KEYCODE_NUMPAD_0..android.view.KeyEvent.KEYCODE_NUMPAD_9 -> { onDigit('0' + (k - android.view.KeyEvent.KEYCODE_NUMPAD_0)); true }
                k == android.view.KeyEvent.KEYCODE_DEL -> { onBackspace(); true }
                else -> false
            }
        },
        contentAlignment = Alignment.Center,
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Avatar(name, 64.dp, color = dev.tachyon.android.util.Format.parseColor(color, TColors.Surface2), icon = icon)
            Text(title, style = MaterialTheme.typography.headlineMedium)
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.height(18.dp), verticalAlignment = Alignment.CenterVertically) {
                val n = maxOf(PinVm.MIN_LEN, digits.length)
                repeat(n) { i -> Box(Modifier.size(14.dp).clip(CircleShape).background(if (i < digits.length) accent else TColors.Fill)) }
            }
            Text(error ?: " ", color = Color(0xFFFF8A80), fontSize = 14.sp, modifier = Modifier.widthIn(max = 320.dp).heightIn(min = 20.dp))
            val keys = listOf("1", "2", "3", "4", "5", "6", "7", "8", "9", "<", "0", "OK")
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                keys.chunked(3).forEachIndexed { r, row ->
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        row.forEachIndexed { c, k ->
                            Box(
                                Modifier.size(width = if (tv) 64.dp else 72.dp, height = if (tv) 48.dp else 56.dp)
                                    .then(if (r == 0 && c == 0) Modifier.focusRequester(first) else Modifier)
                                    .tvClickable(12f, tv) { when (k) { "<" -> onBackspace(); "OK" -> onSubmit(); else -> onDigit(k[0]) } }
                                    .clip(RoundedCornerShape(12.dp)).background(if (k == "OK") TColors.Text else TColors.Fill),
                                contentAlignment = Alignment.Center,
                            ) { Text(k, color = if (k == "OK") TColors.Ground else TColors.Text, fontWeight = FontWeight.SemiBold, fontSize = 18.sp) }
                        }
                    }
                }
            }
            TButton(cancelLabel, onCancel)
        }
    }
}

/** Who a new profile is for: a rating limit the server applies on every device. */
internal data class Audience(val rating: String?, val label: String, val hint: String)

internal val AUDIENCES = listOf(
    Audience(null, "Everyone", "No limit"),
    Audience("PG-13", "Older kids", "PG-13 and under"),
    Audience("PG", "Kids", "PG and under"),
    Audience("G", "Little kids", "G only"),
)

/** Colour and icon choices for Edit profile: a preview, eight colours and the icons (or the first letter). Works with the D-pad. */
@Composable
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
fun ProfileLookPickers(name: String, color: String, icon: String, onColor: (String) -> Unit, onIcon: (String) -> Unit) {
    val tv = LocalIsTv.current
    val cell = if (tv) 48.dp else 40.dp
    Avatar(name, 56.dp, color = if (color.isEmpty()) null else dev.tachyon.android.util.Format.parseColor(color, TColors.Surface2), icon = icon)
    Text("Colour", color = TColors.Text, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        dev.tachyon.android.util.ProfileLook.colors.forEach { c ->
            val on = color == c
            Box(
                Modifier.size(cell).clip(CircleShape).background(dev.tachyon.android.util.Format.parseColor(c, TColors.Surface2))
                    .border(if (on) 3.dp else 0.dp, TColors.Text, CircleShape)
                    .tvClickable(cell.value, tv) { onColor(c) }
                    .semantics { selected = on; contentDescription = "Colour $c" },
            )
        }
    }
    Text("Icon", color = TColors.Text, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        val options = listOf("" to "First letter of the name") + dev.tachyon.android.util.ProfileLook.icons
        options.forEach { (i, label) ->
            val on = icon == i
            Box(
                Modifier.size(cell).clip(RoundedCornerShape(10.dp)).background(TColors.Fill1)
                    .border(if (on) 2.dp else 0.dp, TColors.Text, RoundedCornerShape(10.dp))
                    .tvClickable(10f, tv) { onIcon(i) }
                    .semantics { selected = on; contentDescription = label },
                contentAlignment = Alignment.Center,
            ) { Text(dev.tachyon.android.util.ProfileLook.mark(name, i), color = TColors.Text, fontSize = if (tv) 22.sp else 18.sp) }
        }
    }
}
