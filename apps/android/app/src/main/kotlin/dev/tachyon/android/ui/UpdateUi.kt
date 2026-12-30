package dev.tachyon.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import dev.tachyon.android.data.AppUpdater
import dev.tachyon.android.data.UpdateState

private fun name(build: Int?) = if (build == null) "unknown" else "0.1.$build"

/** What to say for the state; shared by Home's notice and Settings' row. */
private fun line(u: AppUpdater): String = when (val s = u.state) {
    is UpdateState.Available -> "Version ${name(s.offer.build)} is ready. You have ${name(u.runningBuild)}."
    is UpdateState.Downloading -> "Downloading version ${name(s.offer.build)}" + (s.fraction?.let { " (${(it * 100).toInt()}%)" } ?: "") + "."
    is UpdateState.Ready ->
        if (s.needsPermission) "Android needs your OK before Tachyon can install apps. Allow \"Install unknown apps\" for Tachyon on the screen that opened, then come back here and it carries on."
        else "Downloaded and checked. Press Install on Android's screen to finish. Tachyon restarts when it is done."
    is UpdateState.Failed -> s.message
    is UpdateState.Checking -> "Looking for a new version..."
    is UpdateState.UpToDate -> "Tachyon is up to date."
    is UpdateState.Idle -> "Not checked yet."
}

@Composable
private fun UpdateButtons(u: AppUpdater, withCheck: Boolean) {
    when (val s = u.state) {
        is UpdateState.Downloading -> {
            if (s.fraction != null) LinearProgressIndicator(progress = { s.fraction }, Modifier.fillMaxWidth(), color = LocalAccent.current, trackColor = TColors.Muted.copy(alpha = 0.3f))
            else LinearProgressIndicator(Modifier.fillMaxWidth(), color = LocalAccent.current, trackColor = TColors.Muted.copy(alpha = 0.3f))
            TButton("Cancel", u::cancel)
        }
        is UpdateState.Available, is UpdateState.Ready, is UpdateState.Failed -> {
            if (u.offer != null) TButton(if (s is UpdateState.Failed) "Try again" else "Download and install", u::downloadAndInstall, primary = true)
            if (withCheck) TButton("Check now", u::checkNow)
        }
        is UpdateState.Checking -> {}
        else -> if (withCheck) TButton("Check now", u::checkNow)
    }
}

/** Home: shown only when a newer build exists. */
@Composable
fun UpdateNotice(u: AppUpdater) {
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { u.checkIfDue(); u.onResume() }
    if (u.offer == null) return
    val tv = LocalIsTv.current
    Column(
        Modifier.padding(horizontal = if (tv) 48.dp else 20.dp).fillMaxWidth().widthIn(max = 640.dp).clip(RoundedCornerShape(16.dp)).background(TColors.Surface).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text("A new version is available", fontWeight = FontWeight.SemiBold, fontSize = 16.sp)
        Text(line(u), color = TColors.Muted, fontSize = 13.sp)
        UpdateButtons(u, withCheck = false)
    }
}

/** Settings > App updates. */
@Composable
fun UpdateSettingsRows(u: AppUpdater) {
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { u.onResume() }
    Text("This version: ${name(u.runningBuild)}    Latest: ${name(u.latestBuild)}", fontSize = 14.sp)
    Text(line(u), color = if (u.state is UpdateState.Failed) Color(0xFFFF8A80) else TColors.Muted, fontSize = 13.sp)
    Text("Tachyon looks for a new version when it opens, at most every few hours. Android always asks you to press Install once: an app cannot install itself without you.", color = TColors.Muted, fontSize = 13.sp)
    UpdateButtons(u, withCheck = true)
}
