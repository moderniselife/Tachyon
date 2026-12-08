package dev.tachyon.android

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import dev.tachyon.android.ui.TachyonRoot

class MainActivity : ComponentActivity() {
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
        setContent { TachyonRoot(container) }
    }
}
