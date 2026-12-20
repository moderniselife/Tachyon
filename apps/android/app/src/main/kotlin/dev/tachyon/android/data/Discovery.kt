package dev.tachyon.android.data

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.channels.trySendBlocking
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.channelFlow
import kotlinx.coroutines.flow.distinctUntilChangedBy
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.NetworkInterface
import java.net.SocketTimeoutException

/** A Tachyon server found on the home network. */
data class FoundServer(val id: String, val name: String, val url: String)

/**
 * Finding the server without typing its address: DNS-SD (`_tachyon._tcp`, TXT id / name / v) through
 * NsdManager, and a UDP probe to port 7391 for networks that block mDNS. Both run together; a server
 * seen both ways is listed once (by its id).
 */
object Discovery {
    const val SERVICE_TYPE = "_tachyon._tcp."
    const val PORT = 7391
    const val PROBE = "who is TachyonServer?"

    @Serializable
    private data class Reply(val id: String = "", val name: String = "", val port: Int = 0, val v: String = "")

    private val lenient = Json { ignoreUnknownKeys = true; isLenient = true }

    /** The server behind a UDP answer that came from [host], or null when it isn't a Tachyon answer. */
    fun parseProbeReply(bytes: ByteArray, length: Int, host: String): FoundServer? {
        val r = runCatching { lenient.decodeFromString(Reply.serializer(), String(bytes, 0, length, Charsets.UTF_8)) }.getOrNull() ?: return null
        if (r.id.isBlank() || r.port !in 1..65535) return null
        return FoundServer(r.id, r.name.ifBlank { "Tachyon" }, urlFor(host, r.port))
    }

    /** A server's base URL; IPv6 literals get their brackets. */
    fun urlFor(host: String, port: Int): String {
        val h = host.substringBefore('%')
        return if (h.contains(':')) "http://[$h]:$port" else "http://$h:$port"
    }

    /** Servers announced by mDNS, from NsdManager's TXT records. */
    fun fromTxt(host: String, port: Int, txt: Map<String, ByteArray?>): FoundServer? {
        fun s(k: String) = txt[k]?.let { String(it, Charsets.UTF_8) }.orEmpty()
        val id = s("id")
        if (id.isBlank() || port !in 1..65535) return null
        return FoundServer(id, s("name").ifBlank { "Tachyon" }, urlFor(host, port))
    }

    /** Both ways at once; ends after [seconds]. Each server is emitted once. */
    fun find(context: Context, seconds: Int = 6): Flow<FoundServer> = channelFlow {
        launch { probe(seconds * 1000).collect { send(it) } }
        launch { browse(context, seconds * 1000L).collect { send(it) } }
    }.distinctUntilChangedBy { it.id }.flowOn(Dispatchers.IO)

    /** UDP broadcast probe: to 255.255.255.255 and every interface's own broadcast address. */
    fun probe(timeoutMs: Int): Flow<FoundServer> = callbackFlow {
        val socket = runCatching { DatagramSocket().apply { broadcast = true; soTimeout = 500 } }.getOrNull()
        if (socket == null) { close(); return@callbackFlow }
        val ask = PROBE.toByteArray()
        val targets = buildList {
            add(InetAddress.getByName("255.255.255.255"))
            runCatching {
                NetworkInterface.getNetworkInterfaces().toList().filter { it.isUp && !it.isLoopback }.forEach { ni ->
                    ni.interfaceAddresses.mapNotNull { it.broadcast }.forEach { add(it) }
                }
            }
        }.distinct()
        val sender = launch(Dispatchers.IO) {
            // twice, a second apart: one lost datagram shouldn't hide a server
            repeat(2) {
                targets.forEach { t -> runCatching { socket.send(DatagramPacket(ask, ask.size, t, PORT)) } }
                kotlinx.coroutines.delay(1000)
            }
        }
        val reader = launch(Dispatchers.IO) {
            val end = System.currentTimeMillis() + timeoutMs
            val buf = ByteArray(512)
            while (isActive && System.currentTimeMillis() < end) {
                try {
                    val p = DatagramPacket(buf, buf.size)
                    socket.receive(p)
                    parseProbeReply(buf, p.length, p.address.hostAddress ?: continue)?.let { trySendBlocking(it) }
                } catch (_: SocketTimeoutException) {
                } catch (e: CancellationException) { throw e } catch (_: Exception) { break }
            }
            close()
        }
        awaitClose { sender.cancel(); reader.cancel(); socket.close() }
    }

    /** mDNS browse through NsdManager (services are resolved one at a time, as older Androids need). */
    fun browse(context: Context, timeoutMs: Long): Flow<FoundServer> = callbackFlow {
        val nsd = context.applicationContext.getSystemService(Context.NSD_SERVICE) as? NsdManager
        if (nsd == null) { close(); return@callbackFlow }
        // some devices drop multicast unless an app holds the lock while it listens
        val lock = runCatching {
            (context.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager).createMulticastLock("tachyon-discovery").apply { setReferenceCounted(false); acquire() }
        }.getOrNull()
        val queue = ArrayDeque<NsdServiceInfo>()
        var resolving = false
        lateinit var next: () -> Unit
        next = {
            val info = synchronized(queue) { if (resolving || queue.isEmpty()) null else queue.removeFirst().also { resolving = true } }
            if (info != null) {
                @Suppress("DEPRECATION")
                nsd.resolveService(info, object : NsdManager.ResolveListener {
                    override fun onResolveFailed(si: NsdServiceInfo, code: Int) { synchronized(queue) { resolving = false }; next() }
                    override fun onServiceResolved(si: NsdServiceInfo) {
                        @Suppress("DEPRECATION")
                        val host = si.host?.hostAddress
                        if (host != null) fromTxt(host, si.port, si.attributes)?.let { trySendBlocking(it) }
                        synchronized(queue) { resolving = false }
                        next()
                    }
                })
            }
        }
        val listener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(type: String) {}
            override fun onStartDiscoveryFailed(type: String, code: Int) { close() }
            override fun onStopDiscoveryFailed(type: String, code: Int) {}
            override fun onDiscoveryStopped(type: String) {}
            override fun onServiceLost(si: NsdServiceInfo) {}
            override fun onServiceFound(si: NsdServiceInfo) { synchronized(queue) { queue.addLast(si) }; next() }
        }
        val started = runCatching { nsd.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, listener) }.isSuccess
        if (!started) close()
        val stopper = launch { kotlinx.coroutines.delay(timeoutMs); close() }
        awaitClose {
            stopper.cancel()
            runCatching { nsd.stopServiceDiscovery(listener) }
            runCatching { lock?.release() }
        }
    }
}
