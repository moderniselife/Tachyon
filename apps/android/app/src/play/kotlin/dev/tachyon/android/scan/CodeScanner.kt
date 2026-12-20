package dev.tachyon.android.scan

import android.content.Context
import com.google.mlkit.vision.codescanner.GmsBarcodeScannerOptions
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import com.google.mlkit.vision.barcode.common.Barcode

/** Reads a QR code with Google's code scanner (its own camera screen: Tachyon needs no camera permission). */
object CodeScanner {
    val available: Boolean = true

    fun scan(context: Context, onResult: (String) -> Unit, onFailure: () -> Unit) {
        val options = GmsBarcodeScannerOptions.Builder().setBarcodeFormats(Barcode.FORMAT_QR_CODE).enableAutoZoom().build()
        GmsBarcodeScanning.getClient(context, options).startScan()
            .addOnSuccessListener { onResult(it.rawValue.orEmpty()) }
            .addOnFailureListener { onFailure() }
    }
}
