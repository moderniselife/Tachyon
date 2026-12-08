package dev.tachyon.android.ui

import androidx.compose.foundation.background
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
        Text("TACHYON", fontFamily = SpaceGrotesk, fontWeight = FontWeight.SemiBold, fontSize = 15.sp, letterSpacing = 4.sp, color = TColors.Text)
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
        TTextField(user, { user = it }, "Username", Modifier.focusRequester(focus),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Next))
        TTextField(pass, { pass = it }, "Password", password = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Go),
            keyboardActions = KeyboardActions(onGo = { vm.submit(user, pass) }))
        vm.error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 14.sp) }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            TButton(if (vm.busy) "Please wait..." else if (setup) "Create account" else "Sign in", { vm.submit(user, pass) }, primary = true, enabled = !vm.busy && vm.needsSetup != null)
            TButton("Change server", onChangeServer)
        }
    }
}

@Composable
fun ProfilePicker(settings: Settings, onPick: (Profile) -> Unit, onCancel: (() -> Unit)? = null) {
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
                        Modifier.then(if (i == 0) Modifier.focusRequester(first) else Modifier).tvClickable(16f, tv) { onPick(p) }.padding(8.dp),
                        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Avatar(p.name, if (tv) 72.dp else 80.dp, color = dev.tachyon.android.util.Format.parseColor(p.color, TColors.Surface2))
                        Text(p.name, fontSize = 15.sp, fontWeight = FontWeight.Medium)
                    }
                }
            }
            if (onCancel != null) TButton("Cancel", onCancel)
        }
    }
}
