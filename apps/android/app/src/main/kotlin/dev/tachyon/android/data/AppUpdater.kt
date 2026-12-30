package dev.tachyon.android.data

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings as SystemSettings
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.FileProvider
import java.io.File
import java.io.IOException
import java.security.MessageDigest
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request

/** What the update row and the Home notice show. */
sealed interface UpdateState {
    data object Idle : UpdateState
    data object Checking : UpdateState
    data object UpToDate : UpdateState
    data class Available(val offer: UpdateOffer) : UpdateState
    /** [fraction] is null while the size is unknown. */
    data class Downloading(val offer: UpdateOffer, val fraction: Float?) : UpdateState
    /** Downloaded and checked; Android's installer is open or waiting for "Install unknown apps" to be allowed. */
    data class Ready(val offer: UpdateOffer, val needsPermission: Boolean) : UpdateState
    data class Failed(val offer: UpdateOffer?, val message: String) : UpdateState
}

/**
 * Looks for a newer build of this app on the public release (see [UpdateSource]), downloads it and hands it to
 * Android's installer. A sideloaded app cannot install itself silently: the person presses Install once.
 */
class AppUpdater(
    context: Context,
    private val scope: CoroutineScope,
    private val fireTv: Boolean,
    private val tv: Boolean,
    private val running: Int,
    private val client: OkHttpClient = OkHttpClient(),
    private val now: () -> Long = System::currentTimeMillis,
) {
    private val app = context.applicationContext
    private val prefs = app.getSharedPreferences("app_update", Context.MODE_PRIVATE)
    private val dir = File(app.cacheDir, "updates")
    private var release: ReleaseInfo? = null
    private var job: Job? = null
    private var lastAttempt = 0L

    var state by mutableStateOf<UpdateState>(UpdateState.Idle); private set
    val runningBuild: Int get() = running
    /** The newest build on the release, when we know it (also when it isn't newer than this one). */
    var latestBuild by mutableStateOf<Int?>(null); private set
    /** An update is there to take (drives the Home notice). */
    val offer: UpdateOffer? get() = when (val s = state) {
        is UpdateState.Available -> s.offer
        is UpdateState.Downloading -> s.offer
        is UpdateState.Ready -> s.offer
        is UpdateState.Failed -> s.offer
        else -> null
    }

    init {
        clearOldDownloads()
        // What we saw last time, so the notice shows at once and offline.
        prefs.getString("release", null)?.let { cached ->
            (AppUpdateLogic.parseRelease(200, cached) as? ReleaseParse.Ok)?.let { show(it.release) }
        }
    }

    private fun show(r: ReleaseInfo) {
        release = r
        latestBuild = AppUpdateLogic.latestBuild(r)
        state = AppUpdateLogic.newerOffer(r, fireTv, tv, running)?.let { UpdateState.Available(it) } ?: if (latestBuild != null) UpdateState.UpToDate else UpdateState.Idle
    }

    /** On launch and when Home opens: asks GitHub at most every six hours, and says nothing if it can't. */
    fun checkIfDue() {
        val t = now()
        if (t - prefs.getLong("checkedAt", 0) < UpdateSource.CHECK_EVERY_MS || t - lastAttempt < 10 * 60_000) return
        check(userAsked = false)
    }

    /** "Check now". */
    fun checkNow() = check(userAsked = true)

    private fun check(userAsked: Boolean) {
        if (state is UpdateState.Downloading || state is UpdateState.Checking) return
        lastAttempt = now()
        val before = state
        if (userAsked) state = UpdateState.Checking
        scope.launch {
            val parsed = withContext(Dispatchers.IO) { fetch() }
            when (parsed) {
                is ReleaseParse.Ok -> {
                    prefs.edit().putLong("checkedAt", now()).apply()
                    show(parsed.release)
                }
                ReleaseParse.RateLimited -> {
                    // Don't ask again for a while; only say so when the person asked.
                    prefs.edit().putLong("checkedAt", now() - UpdateSource.CHECK_EVERY_MS + 30 * 60_000).apply()
                    state = if (userAsked) UpdateState.Failed(null, "GitHub says too many people have asked for updates just now. Try again in a little while.") else restore(before)
                }
                null -> state = if (userAsked) UpdateState.Failed(null, "Could not reach GitHub to look for updates. Check your internet connection and try again.") else restore(before)
                ReleaseParse.Unreadable -> state = if (userAsked) UpdateState.Failed(null, "The list of updates could not be read. Try again later.") else restore(before)
            }
        }
    }

    private fun restore(before: UpdateState) = if (before is UpdateState.Checking) UpdateState.Idle else before

    /** The release answer; null when offline. Also keeps the raw answer for next time. */
    private fun fetch(): ReleaseParse? = try {
        client.newCall(Request.Builder().url(UpdateSource.RELEASE_URL).header("Accept", "application/vnd.github+json").build()).execute().use { r ->
            val body = r.body?.string()
            val parsed = AppUpdateLogic.parseRelease(r.code, body)
            if (parsed is ReleaseParse.Ok && body != null) prefs.edit().putString("release", body).apply()
            parsed
        }
    } catch (_: IOException) { null }

    /** "Download and install". */
    fun downloadAndInstall() {
        val o = offer ?: return
        if (state is UpdateState.Downloading) return
        // Already downloaded and checked (for example after allowing unknown apps): straight to the installer.
        val file = fileFor(o)
        if (file.exists() && problem(file, o) == null) { install(o, file); return }
        state = UpdateState.Downloading(o, 0f)
        job = scope.launch {
            val failure = withContext(Dispatchers.IO) { download(o, file) }
            if (failure != null) { file.delete(); state = UpdateState.Failed(o, failure); return@launch }
            install(o, file)
        }
    }

    fun cancel() {
        job?.cancel()
        release?.let { show(it) }
    }

    /** Back from the "Install unknown apps" screen: carry on if it was allowed. */
    fun onResume() {
        val s = state
        if (s is UpdateState.Ready && s.needsPermission && app.packageManager.canRequestPackageInstalls()) {
            val file = fileFor(s.offer)
            if (file.exists()) install(s.offer, file)
        }
    }

    private fun fileFor(o: UpdateOffer) = File(dir, "Tachyon-update-${o.build}${if (fireTv) "-firetv" else ""}.apk")

    /** Null when downloaded and fine, else what to tell the person. */
    private fun download(o: UpdateOffer, target: File): String? {
        dir.mkdirs()
        dir.listFiles()?.forEach { it.delete() } // only the new file stays
        val part = File(dir, target.name + ".part")
        try {
            client.newCall(Request.Builder().url(o.asset.browser_download_url).build()).execute().use { r ->
                val body = r.body
                if (!r.isSuccessful || body == null) return "The download did not start (error ${r.code}). Try again in a little while."
                val total = body.contentLength().takeIf { it > 0 } ?: o.asset.size.takeIf { it > 0 }
                var done = 0L
                var shown = -1
                body.byteStream().use { input ->
                    part.outputStream().use { out ->
                        val buf = ByteArray(64 * 1024)
                        while (true) {
                            val n = input.read(buf)
                            if (n < 0) break
                            out.write(buf, 0, n)
                            done += n
                            val pct = if (total != null) (done * 100 / total).toInt() else -1
                            if (pct != shown) { shown = pct; state = UpdateState.Downloading(o, total?.let { (done.toFloat() / it).coerceIn(0f, 1f) }) }
                        }
                    }
                }
            }
        } catch (_: IOException) {
            part.delete()
            return "The download stopped before it finished. Check your internet connection and try again."
        }
        if (!part.renameTo(target)) { part.delete(); return "The update could not be saved on this device. Free up some space and try again." }
        return problem(target, o)
    }

    /** Null when the file is the update we expect (checksum, our package, newer, same signing key), else what to tell the person. */
    private fun problem(file: File, o: UpdateOffer): String? {
        o.sha256?.let { want ->
            if (sha256(file) != want) return "The downloaded file is damaged (its checksum does not match), so it was not installed. Try downloading again."
        }
        val pm = app.packageManager
        val archive = archiveInfo(pm, file) ?: return "The downloaded file is not a valid app, so it was not installed. Try downloading again."
        if (archive.packageName != app.packageName) return "The downloaded file is a different app, so it was not installed."
        if (versionCodeOf(archive) <= running) return "The downloaded file is not newer than the version you have, so it was not installed."
        val mine = signers(pm, app.packageName, installed = true)
        val theirs = signers(pm, file.path, installed = false)
        if (mine != null && theirs != null && mine != theirs) {
            return "This update is signed differently from the app on this device, so Android would refuse it. Remove Tachyon and install the new version from the download page instead."
        }
        return null
    }

    private fun install(o: UpdateOffer, file: File) {
        if (!app.packageManager.canRequestPackageInstalls()) {
            state = UpdateState.Ready(o, needsPermission = true)
            openUnknownAppsSettings()
            return
        }
        try {
            val uri = FileProvider.getUriForFile(app, "${app.packageName}.updates", file)
            app.startActivity(
                Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/vnd.android.package-archive")
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK),
            )
            state = UpdateState.Ready(o, needsPermission = false)
        } catch (_: ActivityNotFoundException) {
            state = UpdateState.Failed(o, "This device has no app installer to open the update with. Install the downloaded file from a file manager, or use the download page.")
        } catch (_: IllegalArgumentException) {
            state = UpdateState.Failed(o, "The update could not be handed to Android's installer. Try downloading it again.")
        }
    }

    /** Takes the person to "Install unknown apps" for Tachyon (or the nearest settings screen a TV has). */
    private fun openUnknownAppsSettings() {
        val attempts = listOf(
            Intent(SystemSettings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${app.packageName}")),
            Intent(SystemSettings.ACTION_SECURITY_SETTINGS),
            Intent(SystemSettings.ACTION_SETTINGS),
        )
        for (i in attempts) {
            try { app.startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)); return } catch (_: ActivityNotFoundException) {}
        }
    }

    /** Removes old downloads: everything that is not newer than what runs now (and half-finished ones). */
    private fun clearOldDownloads() {
        dir.listFiles()?.forEach { f ->
            val build = Regex("""update-(\d+)""").find(f.name)?.groupValues?.get(1)?.toIntOrNull()
            if (f.name.endsWith(".part") || build == null || build <= running) f.delete()
        }
    }

    @Suppress("DEPRECATION")
    private fun archiveInfo(pm: PackageManager, file: File) =
        if (Build.VERSION.SDK_INT >= 28) pm.getPackageArchiveInfo(file.path, PackageManager.GET_SIGNING_CERTIFICATES) else pm.getPackageArchiveInfo(file.path, PackageManager.GET_SIGNATURES)

    @Suppress("DEPRECATION")
    private fun versionCodeOf(i: android.content.pm.PackageInfo): Long = if (Build.VERSION.SDK_INT >= 28) i.longVersionCode else i.versionCode.toLong()

    /** The signing certificates of an installed package or an APK file; null when they can't be read. */
    @Suppress("DEPRECATION")
    private fun signers(pm: PackageManager, what: String, installed: Boolean): Set<String>? = runCatching {
        val info = if (installed) {
            if (Build.VERSION.SDK_INT >= 28) pm.getPackageInfo(what, PackageManager.GET_SIGNING_CERTIFICATES) else pm.getPackageInfo(what, PackageManager.GET_SIGNATURES)
        } else archiveInfo(pm, File(what))
        val sigs = if (Build.VERSION.SDK_INT >= 28) info?.signingInfo?.apkContentsSigners else info?.signatures
        sigs?.map { sha256Hex(it.toByteArray()) }?.toSet()?.takeIf { it.isNotEmpty() }
    }.getOrNull()

    private fun sha256(f: File): String {
        val md = MessageDigest.getInstance("SHA-256")
        f.inputStream().use { i -> val buf = ByteArray(64 * 1024); while (true) { val n = i.read(buf); if (n < 0) break; md.update(buf, 0, n) } }
        return md.digest().joinToString("") { "%02x".format(it) }
    }

    private fun sha256Hex(b: ByteArray) = MessageDigest.getInstance("SHA-256").digest(b).joinToString("") { "%02x".format(it) }
}
