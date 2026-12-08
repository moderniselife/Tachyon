package dev.tachyon.android.data

import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.serialization.KSerializer
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import okhttp3.Call
import okhttp3.Callback
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException

val TachyonJson = Json {
    ignoreUnknownKeys = true
    coerceInputValues = true
    explicitNulls = false
    encodeDefaults = true
}

class ApiException(val status: Int, val code: String, override val message: String) : IOException(message) {
    val isUnauthorized get() = status == 401
}

/** What the HTTP layer needs to know about the signed-in session. */
data class Conn(val baseUrl: String, val token: String? = null, val profileId: String? = null)

class ApiClient(
    private val http: OkHttpClient = defaultHttp(),
    private val conn: () -> Conn,
    private val json: Json = TachyonJson,
    /** Called on 401 for non-auth routes so the app can drop the session. */
    var onUnauthorized: () -> Unit = {},
) {
    private val jsonType = "application/json".toMediaType()

    private suspend fun <T> call(
        method: String,
        path: String,
        query: Map<String, String?> = emptyMap(),
        body: String? = null,
        baseOverride: String? = null,
        decode: (String) -> T,
    ): T {
        val c = conn()
        val base = (baseOverride ?: c.baseUrl).trimEnd('/')
        val url = "$base${Api.BASE}$path".toHttpUrl().newBuilder().apply {
            query.forEach { (k, v) -> if (!v.isNullOrEmpty()) addQueryParameter(k, v) }
        }.build()
        val req = Request.Builder().url(url).apply {
            c.token?.let { header("Authorization", "Bearer $it") }
            c.profileId?.let { header("X-Tachyon-Profile", it) }
            header("Accept", "application/json")
            when (method) {
                "GET" -> get()
                "DELETE" -> delete()
                else -> method(method, (body ?: "{}").toRequestBody(jsonType))
            }
        }.build()
        val resp = http.newCall(req).await()
        resp.use { r ->
            val text = r.body?.string().orEmpty()
            if (!r.isSuccessful) {
                val err = runCatching { json.decodeFromString(ApiErrorEnvelope.serializer(), text).error }.getOrNull()
                if (r.code == 401 && !path.startsWith("/auth/")) onUnauthorized()
                throw ApiException(r.code, err?.code ?: "http_${r.code}", err?.message?.ifBlank { null } ?: r.message.ifBlank { "Request failed" })
            }
            return decode(text)
        }
    }

    private suspend fun <T> get(path: String, ser: KSerializer<T>, query: Map<String, String?> = emptyMap(), base: String? = null): T =
        call("GET", path, query, null, base) { json.decodeFromString(ser, it) }

    private suspend fun <T> post(path: String, ser: KSerializer<T>, body: String? = null): T =
        call("POST", path, emptyMap(), body) { json.decodeFromString(ser, it) }

    private suspend fun postUnit(path: String, body: String? = null) = call("POST", path, emptyMap(), body) { }

    // ---- auth ----
    suspend fun setupNeeded(baseUrl: String? = null): Boolean = get("/auth/setup", SetupNeeded.serializer(), base = baseUrl).needed
    suspend fun login(username: String, password: String) =
        post("/auth/login", LoginResponse.serializer(), json.encodeToString(Credentials.serializer(), Credentials(username, password)))
    suspend fun setup(username: String, password: String) =
        post("/auth/setup", LoginResponse.serializer(), json.encodeToString(Credentials.serializer(), Credentials(username, password)))
    suspend fun me() = get("/auth/me", LoginResponse.serializer())

    // ---- browsing ----
    suspend fun home() = get("/home", HomeData.serializer())
    suspend fun libraries() = get("/libraries", ListSerializer(Library.serializer()))
    suspend fun libraryTitles(id: String, filter: String, sort: String, cursor: String?, limit: Int = 60) =
        get("/libraries/$id/titles", Page.serializer(TitleCard.serializer()), mapOf("filter" to filter, "sort" to sort, "limit" to limit.toString(), "cursor" to cursor))
    suspend fun title(id: String) = get("/titles/$id", TitleDetail.serializer())
    suspend fun children(id: String) = get("/titles/$id/children", ListSerializer(TitleCard.serializer()))
    suspend fun next(id: String): TitleCard? = call("GET", "/titles/$id/next") { t ->
        if (t.isBlank() || t.trim() == "null") null else json.decodeFromString(TitleCard.serializer(), t)
    }
    suspend fun search(q: String) = get("/search", SearchResult.serializer(), mapOf("q" to q)).items
    suspend fun status() = get("/status", ServerStatus.serializer())

    // ---- playback ----
    suspend fun play(id: String, profile: DeviceProfile) =
        post("/titles/$id/play", PlaySession.serializer(), json.encodeToString(PlayRequest.serializer(), PlayRequest(profile)))
    suspend fun progress(sessionId: String, positionMs: Long, paused: Boolean) =
        postUnit("/sessions/$sessionId/progress", json.encodeToString(ProgressBody.serializer(), ProgressBody(positionMs, paused)))
    suspend fun stop(sessionId: String, positionMs: Long) =
        postUnit("/sessions/$sessionId/stop", json.encodeToString(StopBody.serializer(), StopBody(positionMs)))
    suspend fun setWatched(id: String, watched: Boolean) =
        if (watched) postUnit("/titles/$id/watched") else call("DELETE", "/titles/$id/watched") { }

    companion object {
        fun defaultHttp(): OkHttpClient = OkHttpClient.Builder()
            .connectTimeout(8, TimeUnit.SECONDS)
            .readTimeout(30, TimeUnit.SECONDS)
            .writeTimeout(15, TimeUnit.SECONDS)
            .build()
    }
}

private suspend fun Call.await(): Response = suspendCancellableCoroutine { cont ->
    cont.invokeOnCancellation { runCatching { cancel() } }
    enqueue(object : Callback {
        override fun onFailure(call: Call, e: IOException) { if (cont.isActive) cont.resumeWithException(e) }
        override fun onResponse(call: Call, response: Response) { cont.resume(response) }
    })
}

object Api { const val BASE = "/api/v1" }
