package dev.tachyon.android

import android.content.res.Configuration
import android.os.Build
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.media3.common.Player
import dev.tachyon.android.data.DeepLink
import dev.tachyon.android.data.InviteLink
import dev.tachyon.android.data.PairLink
import dev.tachyon.android.data.PendingInvite
import dev.tachyon.android.data.PendingPair
import dev.tachyon.android.data.PendingLink
import dev.tachyon.android.ui.LocalInPip
import dev.tachyon.android.ui.PipHost
import dev.tachyon.android.ui.TachyonRoot
import dev.tachyon.android.ui.pipParams
import dev.tachyon.android.ui.pipSupported

class MainActivity : ComponentActivity(), PipHost {
    override var pipPlayer: Player? = null
    private val inPip = mutableStateOf(false)

    override fun updatePip() {
        if (!pipSupported(this)) return
        runCatching { setPictureInPictureParams(pipParams(pipPlayer)) }
    }

    /** Android 8 to 11 have no automatic entry: going home while a video plays enters it here. */
    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        if (Build.VERSION.SDK_INT < 31 && pipPlayer?.isPlaying == true && pipSupported(this)) {
            runCatching { enterPictureInPictureMode(pipParams(pipPlayer)) }
        }
    }

    override fun onPictureInPictureModeChanged(isInPictureInPictureMode: Boolean, newConfig: Configuration) {
        super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
        inPip.value = isInPictureInPictureMode
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val container = (application as TachyonApp).container
        // Ask for the notification permission (media controls) the first time audio starts.
        val askNotifications = registerForActivityResult(androidx.activity.result.contract.ActivityResultContracts.RequestPermission()) { }
        var asked = false
        container.audio.onStart = {
            if (!asked && android.os.Build.VERSION.SDK_INT >= 33 && !container.isTv &&
                checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) != android.content.pm.PackageManager.PERMISSION_GRANTED
            ) { asked = true; askNotifications.launch(android.Manifest.permission.POST_NOTIFICATIONS) }
        }
        if (savedInstanceState == null) takeLink(intent)
        setContent { CompositionLocalProvider(LocalInPip provides inPip.value) { TachyonRoot(container) } }
    }

    /** Already open and a link arrives (singleTop): the same as opening with it. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        takeLink(intent)
    }

    private fun takeLink(intent: Intent?) {
        if (intent?.action != Intent.ACTION_VIEW) return
        InviteLink.parse(intent.dataString)?.let { PendingInvite.invite = it; return }
        if (intent.dataString?.startsWith("tachyon://signin", ignoreCase = true) == true) { dev.tachyon.android.data.EmailSignInLink.parse(intent.dataString)?.let { dev.tachyon.android.data.PendingEmailSignIn.link = it }; return }
        if (intent.dataString?.startsWith("tachyon://pair", ignoreCase = true) == true) { PairLink.parse(intent.dataString)?.let { PendingPair.link = it }; return }
        DeepLink.parse(intent.dataString)?.let { PendingLink.link = it }
    }
}
