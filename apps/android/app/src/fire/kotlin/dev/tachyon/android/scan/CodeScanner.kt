package dev.tachyon.android.scan

import android.content.Context

/** Fire TV build: no Google Play services, so no code scanner (a Fire TV is the screen being signed in, not the phone). */
@Suppress("UNUSED_PARAMETER")
object CodeScanner {
    val available: Boolean = false

    fun scan(context: Context, onResult: (String) -> Unit, onFailure: () -> Unit) = onFailure()
}
