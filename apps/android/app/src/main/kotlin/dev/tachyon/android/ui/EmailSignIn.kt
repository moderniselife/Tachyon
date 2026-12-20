package dev.tachyon.android.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.tachyon.android.AppContainer
import dev.tachyon.android.data.ApiException
import dev.tachyon.android.data.EmailSignInLink
import dev.tachyon.android.data.PendingEmailSignIn
import dev.tachyon.android.data.friendly
import kotlinx.coroutines.launch

/**
 * "Email me a sign-in link" on the sign-in screen, when the server offers it. The link opens a page that signs the browser in,
 * or the app (its "Open the Tachyon app instead" button). On a TV, [pairCode] is the code on screen: opening the link on a phone
 * then signs this TV in, with no typing of a password on the remote.
 */
@Composable
fun EmailLinkPanel(app: AppContainer, server: String, pairCode: String?) {
    val enabled by produceState(false, server) { value = app.api.emailEnabled(server) }
    if (!enabled) return
    val scope = rememberCoroutineScope()
    var open by remember { mutableStateOf(false) }
    var email by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var note by remember { mutableStateOf<String?>(null) }
    if (!open) { TButton("Email me a sign-in link", { open = true }); return }
    val send = {
        if (!busy && email.contains('@')) {
            busy = true; note = null
            scope.launch {
                note = try {
                    app.api.emailLink(server, email, pairCode)
                    if (pairCode != null) "If that email has an account, a link is on its way. Open it on your phone and this TV signs in."
                    else "If that email has an account, a link is on its way. Open it on this device."
                } catch (e: ApiException) { friendly(e) } catch (e: Exception) { "Could not reach the server. Check the connection and try again." }
                busy = false
            }
        }
    }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("We email you a link that works once, for 15 minutes.", color = TColors.Muted, fontSize = 13.sp)
        TTextField(email, { email = it }, "Email", keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Email, imeAction = ImeAction.Send), keyboardActions = KeyboardActions(onSend = { send() }))
        note?.let { Text(it, color = TColors.Muted, fontSize = 13.sp) }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            TButton(if (busy) "Please wait..." else "Send the link", { send() }, primary = true, enabled = !busy && email.contains('@'))
            TButton("Cancel", { open = false; note = null })
        }
    }
}

/** A sign-in link opened in the app (`tachyon://signin?...`): uses it, on its server, and signs in. Shown only while it works or when it needs a code or failed. */
@Composable
fun EmailSignInRunner(app: AppContainer) {
    val link = PendingEmailSignIn.link ?: return
    val scope = rememberCoroutineScope()
    var code by remember(link) { mutableStateOf("") }
    var needsCode by remember(link) { mutableStateOf(false) }
    var error by remember(link) { mutableStateOf<String?>(null) }
    var busy by remember(link) { mutableStateOf(false) }
    fun go(l: EmailSignInLink) {
        busy = true; error = null
        scope.launch {
            try {
                val login = app.api.emailRedeem(l.server, l.token, code.takeIf { needsCode })
                app.store.setServer(l.server)
                app.store.setLogin(login)
                PendingEmailSignIn.link = null
            } catch (e: ApiException) {
                if (e.needsTwoFactorCode) { if (needsCode && code.isNotBlank()) error = "That code is not right. Codes change every 30 seconds."; needsCode = true }
                else error = friendly(e)
            } catch (e: Exception) { error = "Could not reach the server. Check the connection and try again." }
            busy = false
        }
    }
    LaunchedEffect(link) { go(link) }
    if (!needsCode && error == null) return
    TDialog("Sign in", { PendingEmailSignIn.link = null }) {
        if (needsCode) {
            Text("Enter the code from your authenticator app.", color = TColors.Muted, fontSize = 13.sp)
            TTextField(code, { code = it }, "Code", keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Ascii, imeAction = ImeAction.Go), keyboardActions = KeyboardActions(onGo = { go(link) }))
            TButton(if (busy) "Please wait..." else "Sign in", { go(link) }, primary = true, enabled = !busy && code.isNotBlank())
        }
        error?.let { Text(it, color = Color(0xFFFF8A80), fontSize = 13.sp) }
        TButton("Close", { PendingEmailSignIn.link = null })
    }
}
