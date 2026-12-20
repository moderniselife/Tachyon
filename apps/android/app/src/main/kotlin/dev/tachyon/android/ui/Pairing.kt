package dev.tachyon.android.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.qrcode.QRCodeWriter
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.ApiException
import dev.tachyon.android.data.PairLink
import dev.tachyon.android.data.PendingPair
import dev.tachyon.android.data.friendly
import dev.tachyon.android.scan.CodeScanner
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/** A QR code, drawn (white quiet zone and all) so a phone camera reads it from across the room. */
@Composable
fun QrImage(text: String, modifier: Modifier = Modifier) {
    val matrix = remember(text) {
        runCatching { QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, 0, 0, mapOf(EncodeHintType.MARGIN to 0, EncodeHintType.ERROR_CORRECTION to ErrorCorrectionLevel.M)) }.getOrNull()
    } ?: return
    Canvas(modifier.background(Color.White, RoundedCornerShape(12.dp))) {
        val quiet = size.minDimension * 0.06f
        val cell = (size.minDimension - 2 * quiet) / matrix.width
        for (y in 0 until matrix.height) for (x in 0 until matrix.width) {
            if (matrix.get(x, y)) drawRect(Color.Black, Offset(quiet + x * cell, quiet + y * cell), Size(cell + 0.5f, cell + 0.5f))
        }
    }
}

/**
 * The TV's side: asks the server for a code, shows it with a QR code, and asks every two seconds whether a phone said yes.
 * The answer is a session made for this device, which then signs in.
 */
class PairTvVm(private val app: AppContainer, private val server: String) : ViewModel() {
    var code by mutableStateOf<String?>(null); private set
    var failed by mutableStateOf(false); private set
    private var job: Job? = null

    fun begin() {
        job?.cancel()
        job = viewModelScope.launch {
            while (isActive) {
                failed = false; code = null
                try {
                    val start = app.api.pairStart(server, if (dev.tachyon.android.BuildConfig.FIRE_TV) "Fire TV" else if (app.isTv) "Android TV" else "Android")
                    code = start.code
                    val ends = System.currentTimeMillis() + (start.expiresIn - 5) * 1000L
                    while (isActive && System.currentTimeMillis() < ends) {
                        delay(2000)
                        val r = app.api.pairPoll(server, start.code, start.secret)
                        val login = r.login
                        if (r.status == "approved" && login != null) { app.store.setLogin(login); return@launch }
                    }
                    // the code ran out: make a new one
                } catch (e: CancellationException) {
                    throw e
                } catch (e: ApiException) {
                    if (e.status != 404) { failed = true; return@launch }
                } catch (_: Exception) {
                    failed = true; return@launch
                }
            }
        }
    }

    fun stop() { job?.cancel(); job = null; code = null }
    override fun onCleared() { job?.cancel() }
}

/** "Sign in with your phone" on the sign-in screen. On a TV the code shows at once; on a phone it opens on a tap. */
@Composable
fun PairTvPanel(app: AppContainer, server: String) {
    val tv = LocalIsTv.current
    var open by remember { mutableStateOf(tv) }
    val vm: PairTvVm = viewModel(key = "pair-$server", factory = VmFactory { PairTvVm(app, server) })
    LaunchedEffect(open) { if (open) vm.begin() else vm.stop() }
    if (!open) { TButton("Sign in with your phone", { open = true }); return }
    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("Or sign in with your phone", color = TColors.Muted, fontSize = 15.sp)
        val code = vm.code
        if (vm.failed) {
            Text("Could not get a code from the server.", color = Color(0xFFFF8A80), fontSize = 14.sp)
            TButton("Try again", vm::begin)
        } else if (code == null) {
            Text("Getting a code...", color = TColors.Dim, fontSize = 13.sp)
        } else {
            QrImage(PairLink.link(server, code), Modifier.size(if (tv) 200.dp else 180.dp))
            Text(code, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.SemiBold, fontSize = if (tv) 40.sp else 32.sp, letterSpacing = 6.sp)
            Text("On your phone, open Tachyon, then Settings, Sign in a TV. Scan this or type the code there.", color = TColors.Muted, fontSize = 13.sp)
        }
        if (!tv) TButton("Cancel", { open = false })
    }
}

/** The phone's side: scan a TV's code (or type it), say yes, and the TV signs itself in. */
class PairPhoneVm(private val app: AppContainer, private val scope: CoroutineScope) {
    var text by mutableStateOf("")
    var asking by mutableStateOf<Pair<String, String>?>(null); private set
    var done by mutableStateOf<String?>(null); private set
    var error by mutableStateOf<String?>(null); private set
    var busy by mutableStateOf(false); private set

    fun look(input: String, here: String?) {
        error = null
        val link = PairLink.parse(input)
        if (link == null) { error = "That is not a code from a Tachyon TV. It is six letters and numbers."; return }
        lookLink(link, here)
    }

    fun lookLink(link: PairLink, here: String?) {
        error = null
        if (!link.isFor(here)) { error = "That TV is waiting on a different server. Switch to that server on this phone and try again."; return }
        scope.launch {
            busy = true
            try {
                val info = app.api.pairInfo(link.code)
                asking = link.code to info.device
            } catch (e: ApiException) {
                error = if (e.status == 429) "Too many wrong codes. Wait a few minutes and try again."
                    else "That code is wrong or has run out. Check the TV, which shows a new one every ten minutes."
            } catch (e: CancellationException) { throw e
            } catch (e: Exception) { error = friendly(e) } finally { busy = false }
        }
    }

    fun yes() {
        val (code, _) = asking ?: return
        scope.launch {
            busy = true; error = null
            try {
                done = app.api.pairApprove(code).device.ifBlank { "The TV" }
                asking = null; text = ""
            } catch (e: CancellationException) { throw e
            } catch (e: Exception) {
                error = "Could not sign the TV in. The code may have run out; check the TV and try again."
                asking = null
            } finally { busy = false }
        }
    }

    fun cancel() { asking = null; error = null }
    fun another() { done = null }
}

/** Settings > Sign in a TV (phones and tablets). */
@Composable
fun PairPhoneRows(vm: PairPhoneVm, here: String?, who: String) {
    val context = androidx.compose.ui.platform.LocalContext.current
    val asking = vm.asking
    val done = vm.done
    when {
        done != null -> {
            Text("$done is signed in. You can sign it out any time from your devices.", color = TColors.Muted, fontSize = 13.sp)
            TButton("Sign in another TV", vm::another)
        }
        asking != null -> {
            Text("Sign in ${asking.second} as $who?", color = TColors.Text, fontSize = 15.sp)
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TButton(if (vm.busy) "Please wait..." else "Sign in", vm::yes, primary = true, enabled = !vm.busy)
                TButton("Cancel", vm::cancel)
            }
        }
        else -> {
            Text("Open Tachyon on the TV and choose Sign in with your phone. Then type the code it shows here" + (if (CodeScanner.available) ", or scan it." else "."), color = TColors.Muted, fontSize = 13.sp)
            TTextField(vm.text, { vm.text = PairLink.normalise(it).take(6) }, "Code from the TV",
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Go),
                keyboardActions = KeyboardActions(onGo = { vm.look(vm.text, here) }))
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TButton("Next", { vm.look(vm.text, here) }, primary = true, enabled = !vm.busy && vm.text.length == 6)
                if (CodeScanner.available) TButton("Scan the code", {
                    CodeScanner.scan(context, onResult = { vm.look(it, here) }, onFailure = { })
                })
            }
        }
    }
    vm.error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
}

/** A TV code that came in a link (the phone's camera read the QR code): ask, then sign the TV in. */
@Composable
fun PairLinkDialog(app: AppContainer, link: PairLink, here: String?, who: String, onDismiss: () -> Unit) {
    val scope = rememberCoroutineScope()
    val vm = remember(link) { PairPhoneVm(app, scope) }
    LaunchedEffect(link) { vm.lookLink(link, here) }
    TDialog("Sign in a TV", onDismiss) {
        if (vm.asking == null && vm.done == null && vm.error == null) Text("Looking for that TV...", color = TColors.Muted, fontSize = 13.sp)
        PairPhoneRowsLinked(vm, who)
        TButton("Close", onDismiss)
    }
}

@Composable
private fun PairPhoneRowsLinked(vm: PairPhoneVm, who: String) {
    val asking = vm.asking
    val done = vm.done
    when {
        done != null -> Text("$done is signed in. You can sign it out any time from your devices.", color = TColors.Muted, fontSize = 13.sp)
        asking != null -> {
            Text("Sign in ${asking.second} as $who?", color = TColors.Text, fontSize = 15.sp)
            TButton(if (vm.busy) "Please wait..." else "Sign in", vm::yes, primary = true, enabled = !vm.busy)
        }
    }
    vm.error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
}
