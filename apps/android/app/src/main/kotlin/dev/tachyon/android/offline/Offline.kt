package dev.tachyon.android.offline

import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import androidx.core.app.NotificationCompat
import androidx.work.BackoffPolicy
import androidx.work.CoroutineWorker
import androidx.work.Constraints
import androidx.work.ExistingWorkPolicy
import androidx.work.ForegroundInfo
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import dev.tachyon.android.TachyonApp
import dev.tachyon.android.data.*
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import java.io.File
import java.io.IOException
import java.util.concurrent.TimeUnit

/** Whether the device is online, and whether the connection is metered. */
class Connectivity(context: Context) {
    private val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
    private val _online = MutableStateFlow(currentlyOnline())
    val online: StateFlow<Boolean> = _online

    init {
        runCatching {
            cm.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) { _online.value = true }
                override fun onLost(network: Network) { _online.value = currentlyOnline() }
                override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
                    _online.value = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                }
            })
        }
    }

    fun currentlyOnline(): Boolean = runCatching {
        cm.getNetworkCapabilities(cm.activeNetwork)?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true
    }.getOrDefault(false)

    fun metered(): Boolean = runCatching { cm.isActiveNetworkMetered }.getOrDefault(true)
}

/**
 * Asks the server for downloads, hands the copying to WorkManager (with a Wi-Fi-only
 * constraint when the setting is on) and sends offline progress when the network is back.
 */
class OfflineController(
    private val context: Context,
    private val scope: CoroutineScope,
    private val api: ApiClient,
    val store: OfflineStore,
    val network: Connectivity,
    private val wifiOnly: () -> Boolean,
    private val profile: () -> DeviceProfile,
) {
    private val work get() = WorkManager.getInstance(context)

    /** A message for the screen after a request fails (shown once). */
    val lastError = MutableStateFlow<String?>(null)

    init {
        // progress watched offline goes up as soon as there is a network
        scope.launch { network.online.collect { if (it) syncProgress() } }
    }

    private fun constraints() = Constraints.Builder()
        .setRequiredNetworkType(if (wifiOnly()) NetworkType.UNMETERED else NetworkType.CONNECTED)
        .build()

    /** Asks the server to prepare [titleId] at [quality] and starts copying it when it is ready. */
    suspend fun request(titleId: String, quality: String, fileId: String? = null, durationMs: Long? = null, positionMs: Long? = null) {
        lastError.value = null
        val job = try {
            api.createDownload(titleId, quality, profile(), fileId)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            lastError.value = friendly(e)
            return
        }
        val existing = store.get(job.id)
        // a TV often has only a few GB: don't start what can't fit (the server's copy is dropped again)
        val need = job.sizeBytes ?: job.estimatedBytes ?: 0
        val free = runCatching { store.dir.usableSpace }.getOrDefault(Long.MAX_VALUE)
        if (existing?.done != true && !OfflineLogic.hasRoom(free, need)) {
            runCatching { api.deleteDownload(job.id) }
            lastError.value = OfflineLogic.noRoomMessage(free, need)
            return
        }
        store.put(
            existing ?: OfflineItem(
                jobId = job.id, titleId = job.titleId, kind = job.kind,
                title = job.title, subtitle = job.subtitle, bg = job.art?.bg ?: "#1A1E2A", ink = job.art?.ink ?: "#F2F4F8",
                quality = job.quality, sizeBytes = job.sizeBytes ?: job.estimatedBytes ?: 0, durationMs = job.durationMs ?: durationMs,
                positionMs = positionMs ?: 0, addedAt = System.currentTimeMillis(),
            ),
        )
        if (existing?.done != true) enqueueCopy(job.id)
    }

    fun enqueueCopy(jobId: String, replace: Boolean = false) {
        val req = OneTimeWorkRequestBuilder<DownloadWorker>()
            .setInputData(workDataOf(DownloadWorker.JOB to jobId))
            .setConstraints(constraints())
            .setBackoffCriteria(BackoffPolicy.LINEAR, 30, TimeUnit.SECONDS)
            .addTag(TAG)
            .build()
        work.enqueueUniqueWork("dl-$jobId", if (replace) ExistingWorkPolicy.REPLACE else ExistingWorkPolicy.KEEP, req)
    }

    /** The Wi-Fi-only setting changed: unfinished copies are queued again under the new rule. */
    fun applyNetworkRule() {
        store.index.value.items.filter { !it.done && it.phase != Phase.FAILED }.forEach { enqueueCopy(it.jobId, replace = true) }
    }

    /** Tries a failed download again. */
    fun retry(jobId: String) {
        store.patch(jobId) { it.copy(phase = Phase.PREPARING, error = null, progress = 0.0) }
        enqueueCopy(jobId, replace = true)
    }

    /** Stops, forgets and deletes a download, here and on the server. */
    fun remove(jobId: String) {
        work.cancelUniqueWork("dl-$jobId")
        store.remove(jobId)
        scope.launch { runCatching { api.deleteDownload(jobId) } }
    }

    /** Watched on this device: remembered now, sent when online. */
    fun watched(titleId: String, positionMs: Long, durationMs: Long?) {
        val played = OfflineLogic.finished(positionMs, durationMs)
        store.recordProgress(titleId, positionMs, played, System.currentTimeMillis())
        if (network.currentlyOnline()) scope.launch { syncProgress() } else scheduleSync()
    }

    suspend fun syncProgress(): Int =
        if (store.index.value.pending.isEmpty()) 0
        else OfflineSync.flush(store) { api.reportOfflineProgress(it.titleId, it.positionMs, it.played, it.at) }

    /** Sends queued progress later, when any network is up (the app may be closed by then). */
    fun scheduleSync() {
        val req = OneTimeWorkRequestBuilder<SyncWorker>()
            .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
            .build()
        work.enqueueUniqueWork("offline-sync", ExistingWorkPolicy.REPLACE, req)
    }

    companion object {
        const val TAG = "offline-download"
        const val CHANNEL = "downloads"
    }
}

private fun app(context: Context) = (context.applicationContext as TachyonApp).container

/** Waits for the server to finish a download, then copies the file (and its subtitles) into app storage. */
class DownloadWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun getForegroundInfo(): ForegroundInfo = foreground(applicationContext, "Downloading", null)

    override suspend fun doWork(): Result {
        val c = app(applicationContext)
        val jobId = inputData.getString(JOB) ?: return Result.failure()
        val store = c.offline.store
        val item = store.get(jobId) ?: return Result.success()
        if (item.done) return Result.success()
        runCatching { setForeground(foreground(applicationContext, item.title, null)) }
        // 1. wait for the server (original quality is ready at once)
        var job: ServerDownload? = null
        val deadline = System.currentTimeMillis() + 8 * 60_000
        while (true) {
            try {
                job = c.api.downloads().firstOrNull { it.id == jobId }
            } catch (e: CancellationException) {
                throw e
            } catch (e: ApiException) {
                if (e.status == 401) return Result.failure()
                return Result.retry()
            } catch (e: IOException) {
                return Result.retry()
            }
            if (job == null) { store.patch(jobId) { it.copy(phase = Phase.FAILED, error = "The server no longer has this download") }; return Result.failure() }
            when (job.state) {
                "ready" -> break
                "failed" -> { store.patch(jobId) { it.copy(phase = Phase.FAILED, error = job?.error ?: "The server could not prepare it") }; return Result.failure() }
                else -> store.patch(jobId) { it.copy(phase = Phase.PREPARING, progress = job?.progress ?: 0.0) }
            }
            if (System.currentTimeMillis() > deadline) return Result.retry()
            delay(3000)
        }
        val url = job?.fileUrl ?: return Result.retry()
        // 2. copy the file, resuming a partial one
        val dir = store.dir
        val target = File(dir, "$jobId.${OfflineLogic.extension(url)}.part")
        val still = (job.sizeBytes ?: 0) - target.length().coerceAtLeast(0)
        val free = runCatching { dir.usableSpace }.getOrDefault(Long.MAX_VALUE)
        if (!OfflineLogic.hasRoom(free, still)) {
            store.patch(jobId) { it.copy(phase = Phase.FAILED, error = OfflineLogic.noRoomMessage(free, still)) }
            return Result.failure()
        }
        store.patch(jobId) { it.copy(phase = Phase.DOWNLOADING, progress = 0.0, error = null, sizeBytes = job.sizeBytes ?: it.sizeBytes) }
        try {
            var lastNote = 0L
            Downloader.copy({ range -> c.api.openFile(url, range) }, target) { done, total ->
                if (total > 0) {
                    val p = done.toDouble() / total
                    store.patch(jobId) { it.copy(progress = p) }
                    val now = System.currentTimeMillis()
                    if (now - lastNote > 1500) {
                        lastNote = now
                        setProgressAsync(workDataOf("p" to p))
                    }
                }
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: ApiException) {
            if (e.status == 404 || e.status == 403) { store.patch(jobId) { it.copy(phase = Phase.FAILED, error = e.message) }; return Result.failure() }
            return Result.retry()
        } catch (e: IOException) {
            return Result.retry()
        }
        val finalFile = File(dir, "$jobId.${OfflineLogic.extension(url)}")
        finalFile.delete()
        if (!target.renameTo(finalFile)) return Result.retry()
        // 3. subtitles (best effort: the video is already usable without them)
        val subs = job.subtitles.mapNotNull { s ->
            runCatching {
                val f = File(dir, "$jobId.${s.index}.vtt")
                Downloader.copy({ range -> c.api.openFile(s.url, range) }, f) { _, _ -> }
                LocalSub(s.language, s.title, f.name)
            }.getOrNull()
        }
        store.patch(jobId) { it.copy(phase = Phase.DONE, progress = 1.0, file = finalFile.name, subtitleFiles = subs, sizeBytes = finalFile.length()) }
        return Result.success()
    }

    companion object { const val JOB = "job" }
}

/** Sends progress watched offline once there is a network. */
class SyncWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val c = app(applicationContext)
        c.offline.syncProgress()
        return if (c.offline.store.index.value.pending.isEmpty()) Result.success() else Result.retry()
    }
}

private fun foreground(context: Context, title: String, text: String?): ForegroundInfo {
    val nm = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    nm.createNotificationChannel(NotificationChannel(OfflineController.CHANNEL, "Downloads", NotificationManager.IMPORTANCE_LOW))
    val n = NotificationCompat.Builder(context, OfflineController.CHANNEL)
        .setSmallIcon(android.R.drawable.stat_sys_download)
        .setContentTitle(title)
        .setContentText(text ?: "Downloading for offline viewing")
        .setOngoing(true)
        .setOnlyAlertOnce(true)
        .build()
    return if (android.os.Build.VERSION.SDK_INT >= 29) ForegroundInfo(7001, n, android.content.pm.ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC) else ForegroundInfo(7001, n)
}
