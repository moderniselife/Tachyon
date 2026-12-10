package dev.tachyon.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.draw.clip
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

@Composable
private fun CenteredForm(content: @Composable ColumnScope.() -> Unit) {
    val tv = LocalIsTv.current
    Box(Modifier.fillMaxSize().background(TColors.Ground).imePadding(), contentAlignment = Alignment.Center) {
        Column(
            Modifier.widthIn(max = if (tv) 380.dp else 420.dp).fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp, vertical = 24.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
            content = content,
        )
    }
}



@Composable
fun ConnectScreen(vm: ConnectVm, onConnected: () -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
    CenteredForm {
        Logo()
        Spacer(Modifier.height(8.dp))
        Text("Connect to your server", style = MaterialTheme.typography.headlineMedium)
        Text("Enter the address of your Tachyon server. The default port is ${Urls.DEFAULT_PORT}.", color = TColors.Muted, fontSize = 14.sp)
        TTextField(
            vm.input, { vm.input = it; vm.error = null }, "Server address",
            Modifier.focusRequester(focus),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
            keyboardActions = KeyboardActions(onGo = { vm.connect(onConnected) }),
        )
        Text("e.g. 192.168.1.20 or http://tachyon.local:${Urls.DEFAULT_PORT}", color = TColors.Dim, fontSize = 12.sp)
        vm.error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 14.sp) }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            TButton(if (vm.checking) "Connecting..." else "Connect", { vm.connect(onConnected) }, primary = true, enabled = !vm.checking)
            TButton(if (vm.scanning) "Scanning..." else "Find on network", { vm.scan() }, enabled = !vm.scanning)
        }
        if (vm.found.isNotEmpty()) {
            Text("Found", color = TColors.Muted, fontSize = 13.sp)
            LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(horizontal = 6.dp, vertical = 8.dp)) {
                items(vm.found) { url -> Chip(url.removePrefix("http://"), selected = false) { vm.input = url; vm.connect(onConnected) } }
            }
        }
    }
}

@Composable
fun LoginScreen(vm: AuthVm, server: String, onChangeServer: () -> Unit) {
    var user by remember { mutableStateOf("") }
    var pass by remember { mutableStateOf("") }
    var code by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    LaunchedEffect(vm.needsSetup) { runCatching { focus.requestFocus() } }
    val setup = vm.needsSetup == true
    CenteredForm {
        Logo()
        Spacer(Modifier.height(8.dp))
        Text(if (setup) "Create your account" else "Sign in", style = MaterialTheme.typography.headlineMedium)
        Text(
            if (setup) "First run: this becomes the admin account for $server." else server.removePrefix("http://"),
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
        vm.error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 14.sp) }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            TButton(if (vm.busy) "Please wait..." else if (setup) "Create account" else "Sign in", { vm.submit(user, pass, code) }, primary = true, enabled = !vm.busy && vm.needsSetup != null)
            TButton("Change server", onChangeServer)
        }
    }
}

@Composable
fun ProfileGate(app: dev.tachyon.android.AppContainer, settings: Settings, onCancel: (() -> Unit)? = null, onDone: () -> Unit = {}) {
    val vm: PinVm = androidx.lifecycle.viewmodel.compose.viewModel(
        factory = VmFactory { PinVm({ id, pin -> app.api.selectProfile(id, pin) }, { res, p -> app.store.setProfileSession(res, p.id) }) },
    )
    LaunchedEffect(vm.done) { if (vm.done) onDone() }
    if (vm.target?.hasPin == true) PinPad(vm) else ProfilePicker(settings, onPick = vm::pick, onCancel = onCancel, error = vm.error, busy = vm.busy)
}

@Composable
fun ProfilePicker(settings: Settings, onPick: (Profile) -> Unit, onCancel: (() -> Unit)? = null, error: String? = null, busy: Boolean = false) {
    val tv = LocalIsTv.current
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
                        Avatar(p.name, if (tv) 72.dp else 80.dp, color = dev.tachyon.android.util.Format.parseColor(p.color, TColors.Surface2))
                        Text(p.name, fontSize = 15.sp, fontWeight = FontWeight.Medium)
                        if (p.hasPin) Text("PIN", color = TColors.Dim, fontSize = 11.sp)
                    }
                }
            }
            error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 14.sp) }
            if (onCancel != null) TButton("Cancel", onCancel)
        }
    }
}

/** PIN entry for a protected profile: touch keypad, D-pad focusable keys, and hardware number keys. */
@Composable
fun PinPad(vm: PinVm) {
    val p = vm.target ?: return
    PinEntry(
        title = "Enter PIN for ${p.name}", name = p.name, color = p.color, digits = vm.digits, error = vm.error,
        onDigit = vm::digit, onBackspace = vm::backspace, onSubmit = vm::submit, onCancel = vm::cancel,
    )
}

/** The shared keypad: used to unlock a profile and to set, change or remove its PIN in Settings. */
@Composable
fun PinEntry(
    title: String,
    name: String,
    color: String?,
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
            Avatar(name, 64.dp, color = dev.tachyon.android.util.Format.parseColor(color, TColors.Surface2))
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
