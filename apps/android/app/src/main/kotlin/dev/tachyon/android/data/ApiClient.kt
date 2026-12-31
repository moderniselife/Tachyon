package dev.tachyon.android.data

import kotlinx.coroutines.withContext
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.launch
import kotlinx.coroutines.ensureActive
import kotlin.coroutines.coroutineContext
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
import dev.tachyon.android.util.ServerProbe
import dev.tachyon.android.util.ServerState
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException

val TachyonJson = Json {
    ignoreUnknownKeys = true
    coerceInputValues = true
    explicitNulls = false
    encodeDefaults = true
}

class ApiException(
    val status: Int,
    val code: String,
    override val message: String,
    /** Names the server offers to pick from (`error.data.profiles`), e.g. for `choose_profile`. */
    val choices: List<String> = emptyList(),
) : IOException(message) {
    val isUnauthorized get() = status == 401
    /** The account has two-step sign-in: ask for the code from the authenticator app. */
    val needsTwoFactorCode get() = code == "two_factor_required"
    /** An admin stopped this stream: [message] is what they wrote (or the default words). */
    val isStreamStopped get() = code == "stream_stopped"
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
        /** Send no token or profile: for a server the session does not belong to (an invite to another server). */
        anonymous: Boolean = false,
        /** What this device calls itself (`X-Tachyon-Client`), where the server shows it: a TV waiting to be signed in by a phone. */
        clientName: String? = null,
        decode: (String) -> T,
    ): T {
        val c = conn()
        val base = (baseOverride ?: c.baseUrl).trimEnd('/')
        // No server yet: the saved settings load a moment after the app starts, and a request that
        // fires first (queued offline progress being sent) must fail like a lost connection, not crash.
        if (base.isEmpty()) throw IOException("No server set")
        val url = "$base${Api.BASE}$path".toHttpUrl().newBuilder().apply {
            query.forEach { (k, v) -> if (!v.isNullOrEmpty()) addQueryParameter(k, v) }
        }.build()
        val req = Request.Builder().url(url).apply {
            if (!anonymous) {
                c.token?.let { header("Authorization", "Bearer $it") }
                c.profileId?.let { header("X-Tachyon-Profile", it) }
            }
            // the time zone, so recommendations know what time of day it is here
            header("X-Tachyon-Tz-Offset", (java.util.TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 60_000).toString())
            header("Accept", "application/json")
            clientName?.let { header("X-Tachyon-Client", it) }
            when (method) {
                "GET" -> get()
                "DELETE" -> delete()
                else -> method(method, (body ?: "{}").toRequestBody(jsonType))
            }
        }.build()
        // Starting playback waits for the server to open the file, which on a slow remote source
        // can take longer than an ordinary request is allowed.
        val client = if (path.endsWith("/play")) http.newBuilder().readTimeout(PLAY_TIMEOUT_SECS, TimeUnit.SECONDS).build() else http
        val resp = client.newCall(req).await()
        // await() resumes on the caller's thread, often the main one; the body can still be
        // arriving, and Android refuses network reads there (NetworkOnMainThreadException), so read
        // and decode it on the IO threads
        val (code, ok, message, text) = withContext(Dispatchers.IO) {
            resp.use { r -> Reply(r.code, r.isSuccessful, r.message, r.body?.string().orEmpty()) }
        }
        if (!ok) {
            val err = runCatching { json.decodeFromString(ApiErrorEnvelope.serializer(), text).error }.getOrNull()
            if (code == 401 && !path.startsWith("/auth/")) onUnauthorized()
            throw ApiException(code, err?.code ?: "http_$code", err?.message?.ifBlank { null } ?: err?.code?.let { dev.tachyon.android.util.PlaybackErrors.defaultFor(it) } ?: message.ifBlank { "Request failed" }, err?.data?.profiles.orEmpty())
        }
        return withContext(Dispatchers.Default) { decode(text) }
    }

    private data class Reply(val code: Int, val ok: Boolean, val message: String, val text: String)

    private suspend fun <T> get(path: String, ser: KSerializer<T>, query: Map<String, String?> = emptyMap(), base: String? = null): T =
        call("GET", path, query, null, base) { json.decodeFromString(ser, it) }

    private suspend fun <T> post(path: String, ser: KSerializer<T>, body: String? = null): T =
        call("POST", path, emptyMap(), body) { json.decodeFromString(ser, it) }

    private suspend fun putUnit(path: String, body: String? = null) = call("PUT", path, emptyMap(), body) { }

    private suspend fun postUnit(path: String, body: String? = null) = call("POST", path, emptyMap(), body) { }

    /** What the rows showed and what happened (see [Impressions]). */
    suspend fun reportImpressions(body: String) = postUnit("/events/impressions", body)

    // ---- auth ----
    /** `GET /auth/invite/{code}` on another server: is the invite usable, and what is the server called. Sends no sign-in. */
    suspend fun inviteInfo(baseUrl: String, code: String): InviteInfo =
        call("GET", "/auth/invite/${java.net.URLEncoder.encode(code, "UTF-8")}", emptyMap(), null, baseUrl, anonymous = true) { json.decodeFromString(InviteInfo.serializer(), it) }

    /** `POST /auth/invite/{code}`: the account an invite makes (username and password), signed in. */
    suspend fun inviteSignup(baseUrl: String, code: String, username: String, password: String): LoginResponse =
        call("POST", "/auth/invite/${java.net.URLEncoder.encode(code, "UTF-8")}", emptyMap(), json.encodeToString(Credentials.serializer(), Credentials(username, password)), baseUrl, anonymous = true) { json.decodeFromString(LoginResponse.serializer(), it) }

    // ---- a phone signs in the TV (docs/api.md, "Signing in a TV from a phone") ----
    /** The TV: asks [baseUrl] for a short code to show. Sends no sign-in. */
    suspend fun pairStart(baseUrl: String, clientName: String): PairStart =
        call("POST", "/auth/pair/start", emptyMap(), "{}", baseUrl, anonymous = true, clientName = clientName) { json.decodeFromString(PairStart.serializer(), it) }

    /** The TV: has a phone said yes? Answered once with the sign-in made for this TV. A 404 means the code ran out. */
    suspend fun pairPoll(baseUrl: String, code: String, secret: String): PairPoll =
        call("GET", "/auth/pair/${java.net.URLEncoder.encode(code, "UTF-8")}", mapOf("secret" to secret), null, baseUrl, anonymous = true) { json.decodeFromString(PairPoll.serializer(), it) }

    /** The phone: who is waiting behind this code (a 404 for a wrong or old code). */
    suspend fun pairInfo(code: String): PairInfo =
        call("GET", "/auth/pair/${java.net.URLEncoder.encode(code, "UTF-8")}/info", emptyMap(), null) { json.decodeFromString(PairInfo.serializer(), it) }

    /** The phone says yes: the server makes a session of its own for the TV. */
    suspend fun pairApprove(code: String): PairApproved =
        call("POST", "/auth/pair", emptyMap(), kotlinx.serialization.json.buildJsonObject { put("code", kotlinx.serialization.json.JsonPrimitive(code)) }.toString()) { json.decodeFromString(PairApproved.serializer(), it) }

    // ---- email sign-in (docs/api.md, "Email sign-in") ----
    /** Does [baseUrl] offer "Email me a sign-in link"? False when it does not answer. */
    suspend fun emailEnabled(baseUrl: String): Boolean =
        runCatching { call("GET", "/auth/email", emptyMap(), null, baseUrl, anonymous = true) { json.decodeFromString(EmailStatus.serializer(), it) }.enabled }.getOrDefault(false)

    /** The sign-in relay's address when [baseUrl] offers email sign-in through one (for a TV's second QR code), else null. */
    suspend fun emailRelayUrl(baseUrl: String): String? =
        runCatching { call("GET", "/auth/email", emptyMap(), null, baseUrl, anonymous = true) { json.decodeFromString(EmailStatus.serializer(), it) } }
            .getOrNull()?.takeIf { it.enabled }?.relayUrl?.takeIf { it.isNotBlank() }

    /** Settings > Email: this account's address (confirmed or waiting for its link). */
    suspend fun myEmail(): MyEmail = get("/me/email", MyEmail.serializer())

    /** Mails a confirmation link to [email]; it counts once the link is opened. */
    suspend fun setMyEmail(email: String): MyEmail =
        call("PUT", "/me/email", emptyMap(), kotlinx.serialization.json.buildJsonObject { put("email", kotlinx.serialization.json.JsonPrimitive(email.trim())) }.toString()) { json.decodeFromString(MyEmail.serializer(), it) }

    suspend fun clearMyEmail() = call("DELETE", "/me/email") { }

    /** Asks [baseUrl] to mail a sign-in link. [pairCode]: a TV's code, so opening the link signs the TV in as well. */
    suspend fun emailLink(baseUrl: String, email: String, pairCode: String? = null): EmailLinkReply {
        val body = kotlinx.serialization.json.buildJsonObject {
            put("email", kotlinx.serialization.json.JsonPrimitive(email.trim()))
            if (pairCode != null) put("pairCode", kotlinx.serialization.json.JsonPrimitive(pairCode))
        }.toString()
        return call("POST", "/auth/email/link", emptyMap(), body, baseUrl, anonymous = true) { json.decodeFromString(EmailLinkReply.serializer(), it) }
    }

    /** Uses a sign-in link's token (once). [code]: the authenticator code, when the account has two-step sign-in. */
    suspend fun emailRedeem(baseUrl: String, token: String, code: String? = null): LoginResponse {
        val body = kotlinx.serialization.json.buildJsonObject {
            put("token", kotlinx.serialization.json.JsonPrimitive(token))
            if (!code.isNullOrBlank()) put("code", kotlinx.serialization.json.JsonPrimitive(code.trim()))
        }.toString()
        return call("POST", "/auth/email/redeem", emptyMap(), body, baseUrl, anonymous = true) { json.decodeFromString(LoginResponse.serializer(), it) }
    }

    /** Posters for the sign-in screens (public, `GET /auth/backdrop`): absolute addresses, or none. */
    suspend fun backdropPosters(baseUrl: String): List<String> =
        runCatching { get("/auth/backdrop", BackdropPosters.serializer(), base = baseUrl).posters }.getOrDefault(emptyList())
            .map { baseUrl.trimEnd('/') + it + "?w=360" }
    suspend fun setupNeeded(baseUrl: String? = null): Boolean = get("/auth/setup", SetupNeeded.serializer(), base = baseUrl).needed
    /** [code]: the authenticator or recovery code, for accounts with two-step sign-in. */
    suspend fun login(username: String, password: String, code: String? = null) =
        post("/auth/login", LoginResponse.serializer(), json.encodeToString(Credentials.serializer(), Credentials(username, password, code?.trim()?.takeIf { it.isNotEmpty() })))
    suspend fun setup(username: String, password: String) =
        post("/auth/setup", LoginResponse.serializer(), json.encodeToString(Credentials.serializer(), Credentials(username, password)))
    suspend fun me() = get("/auth/me", LoginResponse.serializer())

    /** Switch profile: returns a token bound to [profileId]; a PIN-protected one needs [pin] (403 otherwise). */
    suspend fun selectProfile(profileId: String, pin: String?) =
        post("/auth/profile", LoginResponse.serializer(), json.encodeToString(ProfileSelect.serializer(), ProfileSelect(profileId, pin?.takeIf { it.isNotEmpty() })))

    /** POST /profiles: adds a profile to this account; answers with the account's profiles. */
    suspend fun createProfile(name: String, maxRating: String? = null) =
        post("/profiles", LoginResponse.serializer(), kotlinx.serialization.json.buildJsonObject {
            put("name", kotlinx.serialization.json.JsonPrimitive(name))
            if (maxRating != null) put("maxRating", kotlinx.serialization.json.JsonPrimitive(maxRating))
        }.toString())

    /** PATCH /profiles/{id}: renames one of this account's profiles (the profile, never the sign-in name). */
    suspend fun renameProfile(id: String, name: String) = editProfile(id, name = name)

    /** PATCH /profiles/{id}: name, colour and/or icon (what is null stays; an empty icon goes back to the letter). */
    suspend fun editProfile(id: String, name: String? = null, color: String? = null, icon: String? = null) =
        call("PATCH", "/profiles/$id", emptyMap(), kotlinx.serialization.json.buildJsonObject {
            name?.let { put("name", kotlinx.serialization.json.JsonPrimitive(it)) }
            color?.let { put("color", kotlinx.serialization.json.JsonPrimitive(it)) }
            icon?.let { put("icon", kotlinx.serialization.json.JsonPrimitive(it)) }
        }.toString()) { json.decodeFromString(LoginResponse.serializer(), it) }

    /** Makes a profile the one the account's apps open in (`on = false`: ask again); answers with the profiles. */
    suspend fun setDefaultProfile(id: String, on: Boolean) =
        call("PUT", "/profiles/$id/default", emptyMap(), "{\"default\":$on}") { json.decodeFromString(LoginResponse.serializer(), it) }

    // ---- profile PIN and rating ----
    /** PUT /profiles/{id}/pin. A null [pin] clears it. Explicit nulls must be sent, so the body is built by hand. */
    suspend fun setProfilePin(profileId: String, pin: String?, currentPin: String?) =
        putUnit("/profiles/$profileId/pin", ProfileBodies.pin(pin, currentPin))
    /** PUT /profiles/{id}/rating. A null [maxRating] removes the limit. */
    suspend fun setProfileRating(profileId: String, maxRating: String?) =
        putUnit("/profiles/$profileId/rating", ProfileBodies.rating(maxRating))

    // ---- browsing ----
    suspend fun home() = get("/home", HomeData.serializer())
    suspend fun libraries() = get("/libraries", ListSerializer(Library.serializer()))
    /** [categories]: category ids; titles in all of them, or in any of them when [matchAny]. */
    suspend fun libraryTitles(id: String, filter: String, sort: String, cursor: String?, limit: Int = 60, categories: List<String> = emptyList(), matchAny: Boolean = false) =
        get("/libraries/$id/titles", Page.serializer(TitleCard.serializer()), mapOf("filter" to filter, "sort" to sort, "limit" to limit.toString(), "cursor" to cursor, "categories" to categories.takeIf { it.isNotEmpty() }?.joinToString(","), "match" to "any".takeIf { matchAny && categories.size > 1 }))
    suspend fun title(id: String) = get("/titles/$id", TitleDetail.serializer())

    // ---- courses (docs/api.md, "Courses") ----
    suspend fun courses(library: String, status: String, sort: String, category: String?, cursor: String?, limit: Int = 60) =
        get("/courses", Page.serializer(CourseCard.serializer()), mapOf("library" to library, "status" to status.takeIf { it.isNotEmpty() }, "sort" to sort, "category" to category, "limit" to limit.toString(), "cursor" to cursor))
    suspend fun courseCategories(library: String) = get("/courses/categories", CourseCategories.serializer(), mapOf("library" to library)).categories
    suspend fun course(id: String) = get("/courses/$id", CourseDetail.serializer())
    suspend fun setCourseSpeed(id: String, speed: Float) = putUnit("/courses/$id/speed", "{\"speed\":$speed}")
    suspend fun clearCourseSpeed(id: String) = call("DELETE", "/courses/$id/speed") { }
    /** Marks every lesson done, or forgets all progress. */
    suspend fun setCourseDone(id: String, done: Boolean) = if (done) postUnit("/courses/$id/done") else call("DELETE", "/courses/$id/done") { }
    suspend fun setSectionDone(id: String, sectionId: String, done: Boolean) =
        if (done) postUnit("/courses/$id/sections/$sectionId/done") else call("DELETE", "/courses/$id/sections/$sectionId/done") { }
    suspend fun setLessonDone(id: String, lessonId: String, done: Boolean) =
        if (done) postUnit("/courses/$id/lessons/$lessonId/done") else call("DELETE", "/courses/$id/lessons/$lessonId/done") { }
    suspend fun children(id: String) = get("/titles/$id/children", ListSerializer(TitleCard.serializer()))
    suspend fun next(id: String): TitleCard? = call("GET", "/titles/$id/next") { t ->
        if (t.isBlank() || t.trim() == "null") null else json.decodeFromString(TitleCard.serializer(), t)
    }
    /** The results, and apart from them the matches in categories this profile hid. */
    suspend fun searchAll(q: String, categories: List<String> = emptyList(), matchAny: Boolean = false) =
        get("/search", SearchResult.serializer(), mapOf("q" to q, "categories" to categories.takeIf { it.isNotEmpty() }?.joinToString(","), "match" to "any".takeIf { matchAny && categories.size > 1 }))
    suspend fun search(q: String, categories: List<String> = emptyList(), matchAny: Boolean = false) = searchAll(q, categories, matchAny).items
    suspend fun status() = get("/status", ServerStatus.serializer())

    // ---- playback ----
    suspend fun play(id: String, profile: DeviceProfile, audioIndex: Int? = null, subtitleIndex: Int? = null, startMs: Long? = null, fileId: String? = null, quality: String? = null, qualityReason: String? = null) =
        post("/titles/$id/play", PlaySession.serializer(), json.encodeToString(PlayRequest.serializer(), PlayRequest(profile, audioIndex, subtitleIndex, startMs, fileId, quality, qualityReason)))
    /** The stalls so far (running totals); the answer says whether to keep the quality, step down or go back up. */
    suspend fun sessionQuality(sessionId: String, stalls: Int, bufferingMs: Long, bandwidthKbps: Long? = null, bufferAheadMs: Long? = null) =
        post("/sessions/$sessionId/quality", QualityAdvice.serializer(), json.encodeToString(QualityReport.serializer(), QualityReport(stalls, bufferingMs, bandwidthKbps, bufferAheadMs)))
    suspend fun startStage(sessionId: String): StartStage = get("/sessions/$sessionId/start", StartStage.serializer())
    suspend fun progress(sessionId: String, positionMs: Long, paused: Boolean) =
        postUnit("/sessions/$sessionId/progress", json.encodeToString(ProgressBody.serializer(), ProgressBody(positionMs, paused)))
    suspend fun stop(sessionId: String, positionMs: Long) =
        postUnit("/sessions/$sessionId/stop", json.encodeToString(StopBody.serializer(), StopBody(positionMs)))
    suspend fun setWatched(id: String, watched: Boolean) =
        if (watched) postUnit("/titles/$id/watched") else call("DELETE", "/titles/$id/watched") { }

    // ---- offline downloads ----
    suspend fun downloads() = get("/downloads", ListSerializer(ServerDownload.serializer()))
    suspend fun createDownload(titleId: String, quality: String, profile: DeviceProfile, fileId: String? = null) =
        post("/titles/$titleId/downloads", ServerDownload.serializer(), json.encodeToString(NewDownloadBody.serializer(), NewDownloadBody(quality, profile, fileId)))
    suspend fun deleteDownload(id: String) = call("DELETE", "/downloads/$id") { }
    // ---- connection test ----
    suspend fun connectionPing() = call("GET", "/connection/ping") { }
    suspend fun connectionVerdict(mbps: Double, pingMs: Long) =
        get("/connection/verdict", DeviceVerdictReply.serializer(), mapOf("mbps" to "%.2f".format(java.util.Locale.US, mbps), "pingMs" to pingMs.toString()))
    suspend fun connectionSampleTitle() = get("/connection/sample-title", SampleTitle.serializer())
    suspend fun titleConnectionTest(id: String, clientMbps: Double, pingMs: Long) =
        get("/titles/$id/connection-test", TitleConnectionTest.serializer(), mapOf("clientMbps" to "%.2f".format(java.util.Locale.US, clientMbps), "pingMs" to pingMs.toString()))

    /**
     * Downloads up to `bytes` of test data, for at most `budgetMs` (a slow link is measured with
     * what arrived in time, not waited for), and returns how many bytes arrived after the first
     * chunk and how many nanoseconds they took (the wait for the first byte is the delay, not the
     * speed). Leaving (the coroutine cancelled) hangs up at once.
     */
    suspend fun connectionDownload(bytes: Long, budgetMs: Long = ConnectionLogic.DOWNLOAD_BUDGET_MS): Pair<Long, Long> {
        val c = conn()
        val base = c.baseUrl.trimEnd('/')
        if (base.isEmpty()) throw IOException("No server set")
        val url = "$base${Api.BASE}/connection/test".toHttpUrl().newBuilder().addQueryParameter("bytes", bytes.toString()).build()
        val req = Request.Builder().url(url).get().apply {
            c.token?.let { header("Authorization", "Bearer $it") }
            c.profileId?.let { header("X-Tachyon-Profile", it) }
            header("Accept", "application/octet-stream")
        }.build()
        val call = http.newCall(req)
        // the whole call, body included, ends at the budget
        call.timeout().timeout(budgetMs, TimeUnit.MILLISECONDS)
        return withContext(Dispatchers.IO) {
            // a blocking read does not notice the coroutine being cancelled: hang up instead
            val onLeave = launch { try { awaitCancellation() } finally { call.cancel() } }
            try {
                var first = -1L
                var after = 0L
                try {
                    call.execute().use { r ->
                        if (!r.isSuccessful) throw ApiException(r.code, "http_${r.code}", r.message.ifBlank { "The server did not send the test data." })
                        val src = r.body?.source() ?: throw IOException("The server did not send the test data.")
                        val buf = ByteArray(64 * 1024)
                        while (true) {
                            val n = src.read(buf)
                            if (n < 0) break
                            if (first < 0) first = System.nanoTime() else after += n
                        }
                    }
                } catch (e: IOException) {
                    // the budget ran out (or the link dropped) part way: what arrived counts
                    coroutineContext.ensureActive()
                    if (first < 0) throw e
                }
                if (first < 0) 0L to 0L else after to (System.nanoTime() - first)
            } finally {
                onLeave.cancel()
            }
        }
    }

    suspend fun discordStatus() = get("/me/discord", DiscordStatus.serializer())
    suspend fun discordCode() = post("/me/discord/code", DiscordCode.serializer(), "{}")
    suspend fun discordUnlink() = call("DELETE", "/me/discord") { }
    /** Reports what was watched offline; the server keeps whichever of it and its own record is newer. */
    suspend fun reportOfflineProgress(titleId: String, positionMs: Long, played: Boolean, at: String) =
        postUnit("/titles/$titleId/progress-offline", json.encodeToString(OfflineProgressBody.serializer(), OfflineProgressBody(positionMs, played, at)))
    /** Opens a (possibly relative) file URL for copying, resuming from [range] (`bytes=N-`). The caller closes the response. */
    suspend fun openFile(url: String, range: String?): Response {
        val c = conn()
        val abs = OfflineLogic.absolute(c.baseUrl, url)
        val req = Request.Builder().url(abs).apply {
            c.token?.let { header("Authorization", "Bearer $it") }
            c.profileId?.let { header("X-Tachyon-Profile", it) }
            range?.let { header("Range", it) }
        }.get().build()
        return http.newCall(req).await()
    }

    // ---- OpenSubtitles, preferences, requests ----
    suspend fun subtitlesStatus() = get("/subtitles/status", SubtitlesStatus.serializer()).enabled
    suspend fun preferences() = get("/preferences", Preferences.serializer())
    /** Changes only what's given: the subtitle language (`""` clears it) and/or always-on subtitles. */
    suspend fun setPreferences(subtitleLanguage: String? = null, autoSubtitles: Boolean? = null, noKids: Boolean? = null, dubLanguage: String? = null, dubMix: String? = null): Preferences {
        val body = kotlinx.serialization.json.buildJsonObject {
            // `dubLanguage = ""` clears the dub language (sent as null)
            if (dubLanguage != null) put("dubLanguage", if (dubLanguage.isEmpty()) kotlinx.serialization.json.JsonNull else kotlinx.serialization.json.JsonPrimitive(dubLanguage))
            if (dubMix != null) put("dubMix", kotlinx.serialization.json.JsonPrimitive(dubMix))
            if (noKids != null) put("noKids", kotlinx.serialization.json.JsonPrimitive(noKids))
            if (subtitleLanguage != null) put("subtitleLanguage", kotlinx.serialization.json.JsonPrimitive(subtitleLanguage))
            if (autoSubtitles != null) put("autoSubtitles", kotlinx.serialization.json.JsonPrimitive(autoSubtitles))
        }.toString()
        return call("PUT", "/preferences", emptyMap(), body) { json.decodeFromString(Preferences.serializer(), it) }
    }
    /** What this profile can be dubbed into; `enabled` false hides every dub control. */
    suspend fun dubLanguages() = get("/ai/dub/languages", DubLanguages.serializer())
    suspend fun dubStart(session: String, language: String, mix: String?, positionMs: Long?) =
        post("/ai/dub/start", DubStatus.serializer(), json.encodeToString(DubStartBody.serializer(), DubStartBody(session, language, mix, positionMs)))
    suspend fun dubStatus(session: String) = get("/ai/dub/$session/status", DubStatus.serializer())
    suspend fun searchSubtitles(titleId: String, lang: String) =
        get("/titles/$titleId/subtitles/search", SubtitleHits.serializer(), mapOf("lang" to lang)).items
    suspend fun downloadSubtitle(titleId: String, osFileId: Long, language: String, fileId: String?) =
        post("/titles/$titleId/subtitles/download", SubtitleDownload.serializer(), json.encodeToString(SubtitleDownloadBody.serializer(), SubtitleDownloadBody(osFileId, language, fileId)))
    suspend fun requestsStatus() = get("/requests/status", RequestsStatus.serializer())
    // music requests
    suspend fun musicSearch(q: String) = get("/music/catalog/search", MusicSearch.serializer(), mapOf("q" to q))
    /** The library's music matching [q] (Search's Music chip). */
    suspend fun searchLibraryMusic(q: String) = get("/music/search", LibraryMusicSearch.serializer(), mapOf("q" to q))
    suspend fun artistAlbums(mbid: String) = get("/music/catalog/artists/$mbid/albums", ArtistAlbums.serializer())
    suspend fun musicArtistPage(mbid: String) = get("/music/catalog/artists/$mbid", MusicArtistPage.serializer())
    suspend fun musicAlbumPage(mbid: String) = get("/music/catalog/albums/$mbid", MusicAlbumPage.serializer())
    suspend fun musicRequests(all: Boolean = false) = get("/music/requests", MusicRequests.serializer(), mapOf("scope" to (if (all) "all" else null)))
    suspend fun requestMusic(kind: String, mbid: String, watch: Boolean = false) =
        post("/music/requests", MusicRequested.serializer(), json.encodeToString(NewMusicRequest.serializer(), NewMusicRequest(kind, mbid, watch)))
    // importing a playlist from YouTube
    suspend fun playlistImports() = get("/music/imports", PlaylistImports.serializer())
    suspend fun importPlaylist(url: String, syncMode: String) =
        post("/music/imports", PlaylistImport.serializer(), json.encodeToString(NewPlaylistImport.serializer(), NewPlaylistImport(url, syncMode)))
    suspend fun setImportSync(id: String, syncMode: String) =
        call("PUT", "/music/imports/$id", emptyMap(), json.encodeToString(SyncModeBody.serializer(), SyncModeBody(syncMode))) { json.decodeFromString(PlaylistImport.serializer(), it) }
    suspend fun stopImport(id: String) = call("DELETE", "/music/imports/$id", emptyMap(), null) { }
    // picks for music and books libraries
    suspend fun musicPicks(library: String, genre: String? = null, pick: Int = 0) =
        get("/music/discover", MusicPicks.serializer(), mapOf("library" to library.ifEmpty { null }, "genre" to genre, "pick" to pick.takeIf { it > 0 }?.toString()))
    /** `library` empty is every books library; `kind` ("audiobook" or "ebook") narrows to one form. */
    suspend fun bookPicks(library: String, kind: String? = null, genre: String? = null, pick: Int = 0) =
        get("/books/discover", BookPicks.serializer(), mapOf("library" to library.ifEmpty { null }, "kind" to kind, "genre" to genre, "pick" to pick.takeIf { it > 0 }?.toString()))

    // book requests (audiobooks and e-books)
    suspend fun bookSearch(q: String, kind: String) = get("/books/catalog/search", BookSearch.serializer(), mapOf("q" to q, "kind" to kind))
    suspend fun bookRequests(all: Boolean = false) = get("/books/requests", BookRequests.serializer(), mapOf("scope" to (if (all) "all" else null)))
    suspend fun requestBook(kind: String, work: String) =
        post("/books/requests", MusicRequested.serializer(), json.encodeToString(NewBookRequest.serializer(), NewBookRequest(kind, work)))
    suspend fun bookRequestAction(id: String, action: String) =
        if (action == "remove") call("DELETE", "/books/requests/$id", emptyMap(), null) { } else postUnit("/books/requests/$id/$action")
    suspend fun musicRequestAction(id: String, action: String) =
        if (action == "remove") call("DELETE", "/music/requests/$id", emptyMap(), null) { } else postUnit("/music/requests/$id/$action")
    suspend fun requestSearch(q: String) = get("/requests/search", RequestHits.serializer(), mapOf("q" to q)).items
    suspend fun createRequest(mediaType: String, tmdbId: Long, seasons: List<Int>? = null, episodes: List<EpisodeRef>? = null) =
        post("/requests", CreatedRequest.serializer(), json.encodeToString(CreateRequestBody.serializer(), CreateRequestBody(mediaType, tmdbId, seasons, episodes)))
    /** What TMDB knows about a title the library may not have (`media` is `movie` or `tv`). */
    suspend fun tmdbTitle(media: String, tmdbId: Long) = get("/tmdb/$media/$tmdbId", TmdbTitle.serializer())
    /** A show's seasons with their episodes by TMDB id, shaped like [missing]. */
    suspend fun showSeasons(tmdbId: Long) = get("/requests/shows/$tmdbId/seasons", MissingReport.serializer())
    /** The open requests for a title (a film, or a show) by TMDB id. */
    suspend fun requestsFor(media: String, tmdbId: Long) = get("/requests/for/$media/$tmdbId", TitleRequests.serializer())
    suspend fun missing(titleId: String) = get("/titles/$titleId/missing", MissingReport.serializer())
    suspend fun myRequests() = get("/requests", MediaRequests.serializer()).items
    suspend fun cancelRequest(id: String) = call("DELETE", "/requests/$id") { }

    // ---- watchlist, favourites, collections, playlists, queues ----
    suspend fun marks() = get("/marks", Marks.serializer())
    suspend fun setRating(id: String, rating: Int?) =
        if (rating != null) putUnit("/titles/$id/rating", "{\"rating\":$rating}") else call("DELETE", "/titles/$id/rating") { }

    // ---- taste and Discover ----
    // YouTube
    suspend fun youtubeStatus() = get("/youtube/status", YouTubeStatus.serializer())
    suspend fun youtubeHome() = get("/youtube/home", YouTubeHome.serializer())
    suspend fun youtubeFeed(feed: YouTubeFeed) = get("/youtube/feed/${feed.path}", YouTubeList.serializer(), mapOf("limit" to "60")).items
    suspend fun youtubeSearch(q: String) = get("/youtube/search", YouTubeList.serializer(), mapOf("q" to q, "limit" to "40")).items
    suspend fun youtubeChannel(id: String) = get("/youtube/channel/$id", YouTubeChannelPage.serializer(), mapOf("limit" to "60"))
    suspend fun youtubePlay(id: String, restart: Boolean = false, maxHeight: Int? = null, startS: Double? = null) =
        post("/youtube/videos/$id/play", YouTubePlay.serializer(), kotlinx.serialization.json.buildJsonObject {
            put("restart", kotlinx.serialization.json.JsonPrimitive(restart))
            if (startS != null && startS > 0) put("startS", kotlinx.serialization.json.JsonPrimitive(startS))
            if (maxHeight != null) put("maxHeight", kotlinx.serialization.json.JsonPrimitive(maxHeight))
        }.toString())
    suspend fun youtubeProgress(id: String, positionS: Double, durationS: Double?) =
        postUnit("/youtube/videos/$id/progress", kotlinx.serialization.json.buildJsonObject {
            put("positionS", kotlinx.serialization.json.JsonPrimitive(positionS))
            if (durationS != null) put("durationS", kotlinx.serialization.json.JsonPrimitive(durationS))
        }.toString())
    suspend fun youtubeStop(session: String) = postUnit("/youtube/sessions/$session/stop")
    /** Signs this profile in with cookies (a cookies.txt file's text, or a Cookie-Editor JSON export). */
    suspend fun youtubeSignIn(cookies: String) =
        post("/youtube/link", YouTubeStatus.serializer(), kotlinx.serialization.json.buildJsonObject { put("cookies", kotlinx.serialization.json.JsonPrimitive(cookies)) }.toString())
    suspend fun youtubeSignOut() = call("DELETE", "/youtube/link", emptyMap(), null) { json.decodeFromString(YouTubeStatus.serializer(), it) }
    suspend fun youtubeMarkWatched(on: Boolean) = call("PUT", "/youtube/link", emptyMap(), "{\"markWatched\":$on}") { json.decodeFromString(YouTubeStatus.serializer(), it) }

    // Plex watch history
    // ---- watch history from other services (Netflix's download, any CSV) ----
    suspend fun historyImports() = get("/history/imports", HistoryImports.serializer())
    /** The server matches it in the background; a "Download all" file with several profiles throws `choose_profile`. */
    /** `replace` forgets what that service already imported first; otherwise the titles are added. */
    suspend fun importHistory(source: String, text: String, profileName: String? = null, replace: Boolean = false) =
        postUnit("/history/imports", json.encodeToString(HistoryUpload.serializer(), HistoryUpload(source, text, profileName, if (replace) "replace" else "add")))
    suspend fun forgetHistoryImport(source: String) = call("DELETE", "/history/imports/${java.net.URLEncoder.encode(source, "UTF-8")}", emptyMap(), null) { }

    suspend fun plexWatchStatus() = get("/plex-watch/status", PlexWatchStatus.serializer())
    suspend fun plexLinkStart(short: Boolean) = call("POST", "/plex-watch/link/start", if (short) mapOf("short" to "1") else emptyMap(), null) { json.decodeFromString(PlexLinkStart.serializer(), it) }
    suspend fun plexLinkPoll() = post("/plex-watch/link/poll", PlexLinkPoll.serializer())
    suspend fun plexUnlink() = call("DELETE", "/plex-watch/link", emptyMap(), null) { }
    suspend fun plexSyncNow() = postUnit("/plex-watch/sync")
    suspend fun plexWatchPrefs(sendToPlex: Boolean) = putUnit("/plex-watch/prefs", "{\"sendToPlex\":$sendToPlex}")

    suspend fun tuneNext() = get("/taste/next", TuneNext.serializer(), mapOf("count" to "10")).items
    suspend fun rateTitle(id: String, rating: String) = postUnit("/taste/rate", "{\"titleId\":\"$id\",\"rating\":\"$rating\"}")
    suspend fun tunePrompt() = get("/taste/prompt", TunePromptState.serializer()).show
    suspend fun tunePromptAction(action: String) = postUnit("/taste/prompt", "{\"action\":\"$action\"}")
    suspend fun taste() = get("/taste", Taste.serializer())
    suspend fun saveTaste(u: TasteUpdate) = call("PUT", "/taste", emptyMap(), json.encodeToString(TasteUpdate.serializer(), u)) { json.decodeFromString(Taste.serializer(), it) }
    suspend fun tasteGenres() = get("/taste/genres", ListSerializer(GenreOption.serializer()))
    suspend fun tasteCandidates(kind: String, q: String) = get("/taste/titles", SearchResult.serializer(), mapOf("kind" to kind, "q" to q.trim().ifEmpty { null })).items
    suspend fun discover(pick: Int, genre: String?) = get("/discover", DiscoverPage.serializer(), mapOf("pick" to pick.takeIf { it > 0 }?.toString(), "genre" to genre))
    suspend fun whatToWatch(c: WtwChoices) = get("/what-to-watch", WhatToWatchPage.serializer(), c.query())
    suspend fun notInterested(id: String) = postUnit("/titles/$id/not-interested")
    suspend fun recordDiscoverOpen(id: String) = runCatching { postUnit("/taste/events", "{\"titleId\":\"$id\",\"kind\":\"open\",\"source\":\"discover\"}") }
    /** What this profile hearted, newest first. */
    suspend fun favorites() = get("/favorites", Page.serializer(TitleCard.serializer()), mapOf("limit" to "60"))
    /** [kind]: "movie" or "show" for one kind only (the My List tabs); null for both. */
    suspend fun watchlist(cursor: String?, kind: String? = null) = get("/watchlist", Page.serializer(TitleCard.serializer()), mapOf("cursor" to cursor, "limit" to "60", "kind" to kind))
    suspend fun setWatchlist(id: String, on: Boolean) = if (on) putUnit("/titles/$id/watchlist") else call("DELETE", "/titles/$id/watchlist") { }
    /** The title page opened: the server prepares the file Play would start (one round trip to a slow source). */
    suspend fun warm(id: String) = postUnit("/titles/$id/warm")
    suspend fun setFavorite(id: String, on: Boolean) = if (on) putUnit("/titles/$id/favorite") else call("DELETE", "/titles/$id/favorite") { }
    /** Marks the copies of a movie, episode, season or show as the wrong language and asks for the English version. */
    /** What people can pick from when reporting a problem; none from an older server. */
    suspend fun issueProblems(): List<IssueProblem> = try {
        get("/issues/problems", IssueProblemList.serializer()).items
    } catch (e: ApiException) {
        if (e.status == 404) emptyList() else throw e
    }
    /** Reports a problem with a film, show, season or episode; the admins are told. */
    suspend fun reportIssue(titleId: String, problem: String, message: String? = null) =
        postUnit("/issues", json.encodeToString(NewIssue.serializer(), NewIssue(titleId, problem, message?.trim()?.takeIf { it.isNotEmpty() })))
    suspend fun markWrongLanguage(id: String) = post("/titles/$id/wrong-language", WrongLanguageResult.serializer(), "{\"request\":true}")
    suspend fun collections() = get("/collections", ListSerializer(CollectionSummary.serializer()))
    /** Collections worth browsing, or found by name. */
    suspend fun collections(query: String?, byName: Boolean) =
        get("/collections", ListSerializer(CollectionSummary.serializer()), mapOf("q" to query, "sort" to if (byName) "name" else null))
    suspend fun charts() = get("/charts", ChartsResponse.serializer()).charts
    /** A country's charts (the server's own when null), with the countries there are. */
    suspend fun chartsPage(region: String?) = get("/charts", ChartsResponse.serializer(), mapOf("region" to region))

    /** kind: all, shows or movies. */
    suspend fun categories(kind: String = "all") = get("/categories", CategoryGroups.serializer(), mapOf("kind" to kind)).groups

    /** A group (`topics`, `decades`...) or a node of the category tree: what is under it, a page at a time. */
    suspend fun categoryTree(parent: String, kind: String = "all", cursor: String? = null, limit: Int = 60) =
        get("/categories/tree", TreeLevel.serializer(), mapOf("parent" to parent, "kind" to kind, "cursor" to cursor, "limit" to limit.toString()))

    /** Names containing [q] at every level of the tree. */
    suspend fun categorySearch(q: String, kind: String = "all") =
        get("/categories/tree", TreeLevel.serializer(), mapOf("q" to q, "kind" to kind, "limit" to "40")).items

    /** What a picked category id is called (with what it sits under): "Thrillers > Heist". */
    suspend fun categoryName(id: String): String {
        val p = categoryTree(id, limit = 1).parent ?: return id
        return (p.path.map { it.name } + p.name).joinToString(" > ")
    }

    /** Everything this profile may hide, and what it has hidden. */
    suspend fun hiddenCategories() = get("/categories/hidden", HideRows.serializer()).categories
    /** Replaces the profile's hide list. */
    suspend fun setHiddenCategories(ids: List<String>): List<HideRow> =
        call("PUT", "/categories/hidden", emptyMap(), "{\"ids\":" + json.encodeToString(ListSerializer(kotlinx.serialization.serializer<String>()), ids) + "}") { json.decodeFromString(HideRows.serializer(), it).categories }

    suspend fun category(id: String, kind: String = "all", with: String? = null, sort: String = "best", limit: Int = 24, cursor: String? = null) =
        get("/categories/${java.net.URLEncoder.encode(id, "UTF-8").replace("+", "%20")}", CategoryPage.serializer(),
            mapOf("kind" to kind, "with" to with, "sort" to sort, "limit" to limit.toString(), "cursor" to cursor))

    /** New & Hot's For you (days 7) or Coming soon (days 60), filtered by a chip. */
    suspend fun newHot(chip: String = "all", region: String? = null, days: Int = 7) =
        get("/new-hot", NewHotForYou.serializer(), mapOf("chip" to chip, "region" to region, "days" to days.toString()))
    /** What this profile put on its list that isn't here yet. */
    suspend fun wanted() = get("/wanted", WantedResponse.serializer()).items
    /** Puts a title on (or takes it off) the profile's list; the server tells them when it arrives. */
    suspend fun setWanted(it: ChartItem, on: Boolean) =
        if (on) putUnit("/wanted/${it.mediaType}/${it.tmdbId}", json.encodeToString(WantedBody.serializer(), WantedBody(it.title, it.year, it.poster)))
        else call("DELETE", "/wanted/${it.mediaType}/${it.tmdbId}") { }
    /** When the server restarts for an update, if it's about to (unix seconds). */
    suspend fun restartNotice(): Long? = serverNotice()?.restartAt
    /** The restart notice with the update vote, if the server has one (null when it can't be reached). */
    suspend fun serverNotice(): ServerNotice? = runCatching { get("/server/notice", ServerNotice.serializer()) }.getOrNull()
    /** The vote and what this account chose; null when signed out or nothing waits. */
    suspend fun updatePoll(): UpdatePoll? = runCatching { get("/update/poll", UpdatePoll.serializer()) }.getOrNull()
    /** Vote for [choice]; null when the vote has closed. */
    suspend fun voteUpdate(choice: String): UpdatePoll? = runCatching {
        post("/update/vote", UpdatePoll.serializer(), kotlinx.serialization.json.buildJsonObject { put("choice", kotlinx.serialization.json.JsonPrimitive(choice)) }.toString())
    }.getOrNull()

    /** One look at /health: up, slow (no answer in 10 s) or down (refused, or a proxy's 502/503/504). */
    private suspend fun probeServer(): ServerState = try {
        val c = conn()
        val req = Request.Builder().url("${c.baseUrl.trimEnd('/')}${Api.BASE}/health").get().build()
        http.newBuilder().callTimeout(10, TimeUnit.SECONDS).build().newCall(req).await().use { ServerProbe.classify(it.code) }
    } catch (e: kotlin.coroutines.cancellation.CancellationException) {
        throw e
    } catch (e: Throwable) {
        ServerProbe.classifyFailure(e)
    }

    /** Is Tachyon there? A refusal has to repeat 1.5 s later before it counts as a restart. */
    suspend fun serverState(): ServerState = ServerProbe.confirmed(probeServer()) { kotlinx.coroutines.delay(1500); probeServer() }

    // ---- watch together ----
    private fun partyBody(vararg pairs: Pair<String, Any?>) = kotlinx.serialization.json.buildJsonObject {
        for ((k, v) in pairs) when (v) {
            is Boolean -> put(k, kotlinx.serialization.json.JsonPrimitive(v))
            is Number -> put(k, kotlinx.serialization.json.JsonPrimitive(v))
            is String -> put(k, kotlinx.serialization.json.JsonPrimitive(v))
        }
    }.toString()
    suspend fun createParty(titleId: String, positionMs: Long, playing: Boolean) =
        post("/parties", Party.serializer(), partyBody("titleId" to titleId, "positionMs" to positionMs, "playing" to playing))
    suspend fun party(code: String) = get("/parties/${PartySync.normalise(code)}", Party.serializer())
    suspend fun partyBeat(code: String, positionMs: Long, buffering: Boolean) =
        post("/parties/$code/beat", Party.serializer(), partyBody("positionMs" to positionMs, "buffering" to buffering))
    suspend fun partyControl(code: String, playing: Boolean, positionMs: Long, titleId: String? = null) =
        post("/parties/$code/control", Party.serializer(), partyBody("playing" to playing, "positionMs" to positionMs, "titleId" to titleId))
    suspend fun leaveParty(code: String) = postUnit("/parties/$code/leave", "{}")
    suspend fun createLiveParty(channelId: String) = post("/parties", Party.serializer(), partyBody("channelId" to channelId))
    /** A Live TV party: move everyone to [channelId]. */
    suspend fun partyChannel(code: String, channelId: String) = post("/parties/$code/control", Party.serializer(), partyBody("channelId" to channelId))

    /** A trailer for a movie or show in the library: TMDB's, else one found on YouTube. */
    suspend fun titleTrailer(id: String) = get("/titles/$id/trailer", TrailerKey.serializer()).key
    suspend fun chartTrailer(it: ChartItem) = get("/charts/trailer/${it.mediaType}/${it.tmdbId}", TrailerKey.serializer()).key
    suspend fun collection(id: String) = get("/collections/$id", CollectionSummary.serializer())
    suspend fun collectionTitles(id: String, cursor: String?) =
        get("/collections/$id/titles", Page.serializer(TitleCard.serializer()), mapOf("cursor" to cursor, "limit" to "60"))
    suspend fun playlists() = get("/playlists", ListSerializer(PlaylistSummary.serializer()))
    suspend fun playlist(id: String) = get("/playlists/$id", PlaylistDetail.serializer())
    suspend fun createPlaylist(name: String, titleIds: List<String>? = null) =
        post("/playlists", PlaylistSummary.serializer(), json.encodeToString(CreatePlaylist.serializer(), CreatePlaylist(name, null, titleIds)))
    suspend fun addToPlaylist(id: String, titleIds: List<String>) =
        postUnit("/playlists/$id/items", json.encodeToString(TitleIdsBody.serializer(), TitleIdsBody(titleIds)))
    suspend fun removeFromPlaylist(id: String, itemId: String) = call("DELETE", "/playlists/$id/items/$itemId") { }
    suspend fun deletePlaylist(id: String) = call("DELETE", "/playlists/$id") { }
    suspend fun createQueue(req: QueueRequest) =
        post("/queues", PlayQueue.serializer(), json.encodeToString(QueueRequest.serializer(), req))
    suspend fun queue(id: String) = get("/queues/$id", PlayQueue.serializer())
    suspend fun queueNext(id: String) = post("/queues/$id/next", QueueStep.serializer())
    suspend fun queuePrevious(id: String) = post("/queues/$id/previous", QueueStep.serializer())

    // ---- Live TV and DVR ----
    suspend fun liveStatus() = get("/livetv/status", LiveStatus.serializer())
    suspend fun liveChannels(nowNext: Boolean = true) = get("/livetv/channels", ChannelList.serializer(), mapOf("nowNext" to nowNext.toString())).items
    suspend fun setChannelFavourite(id: String, on: Boolean) =
        if (on) call("PUT", "/livetv/channels/$id/favourite", body = "{}") { } else call("DELETE", "/livetv/channels/$id/favourite") { }
    /** Channels a page at a time (a server can have 20,000), matching [q] (name or number), in a
     *  [network]; [around] a channel instead of from [offset] (the ones either side, for zapping). */
    suspend fun liveChannelPage(
        q: String? = null, network: String? = null, offset: Int = 0, limit: Int = 60,
        nowNext: Boolean = true, around: String? = null,
    ) = get(
        "/livetv/channels", ChannelList.serializer(),
        mapOf(
            "nowNext" to nowNext.toString(), "q" to q?.trim()?.ifEmpty { null }, "network" to network,
            "offset" to if (around == null) offset.toString() else null, "limit" to limit.toString(), "around" to around,
        ),
    )
    /** The networks, in order; none from an older server. */
    suspend fun liveNetworks(preview: Int = 0): List<LiveNetwork> = try {
        get("/livetv/networks", LiveNetworkList.serializer(), mapOf("preview" to preview.takeIf { it > 0 }?.toString())).items
    } catch (e: ApiException) {
        if (e.status == 404) emptyList() else throw e
    }
    /** One network with a page of its channels (what is on now and next), narrowed to a category or words. */
    suspend fun liveNetwork(id: String, offset: Int = 0, limit: Int = 60, category: String? = null, q: String? = null) =
        get("/livetv/networks/${java.net.URLEncoder.encode(id, "UTF-8").replace("+", "%20")}", LiveNetwork.serializer(),
            mapOf("offset" to offset.toString(), "limit" to limit.toString(), "category" to category, "q" to q?.trim()?.ifEmpty { null }))
    suspend fun liveGuide(startIso: String?, endIso: String?, channelIds: List<String>? = null) =
        get("/livetv/guide", Guide.serializer(), mapOf("start" to startIso, "end" to endIso, "channelIds" to channelIds?.joinToString(",")))
    suspend fun livePlay(channelId: String, profile: DeviceProfile) =
        post("/livetv/channels/$channelId/play", LivePlaySession.serializer(), json.encodeToString(PlayRequest.serializer(), PlayRequest(profile)))
    suspend fun liveStop(sessionId: String) = postUnit("/livetv/sessions/$sessionId/stop")
    suspend fun recordings(state: String? = null) = get("/livetv/recordings", RecordingList.serializer(), mapOf("state" to state)).items
    suspend fun record(programmeId: String) =
        post("/livetv/recordings", Recording.serializer(), json.encodeToString(RecordProgramme.serializer(), RecordProgramme(programmeId)))
    suspend fun deleteRecording(id: String) = call("DELETE", "/livetv/recordings/$id") { }
    suspend fun rules() = get("/livetv/rules", RuleList.serializer()).items
    suspend fun recordSeries(programmeId: String) =
        post("/livetv/rules", Rule.serializer(), json.encodeToString(RuleFromProgramme.serializer(), RuleFromProgramme(programmeId)))
    suspend fun deleteRule(id: String) = call("DELETE", "/livetv/rules/$id") { }

    // ---- music ----
    suspend fun artists(library: String?, cursor: String?) =
        get("/music/artists", Page.serializer(ArtistCard.serializer()), mapOf("library" to library, "cursor" to cursor, "limit" to "100"))
    suspend fun artist(id: String) = get("/music/artists/$id", ArtistDetail.serializer())
    suspend fun albums(library: String?, sort: String, cursor: String?) =
        get("/music/albums", Page.serializer(AlbumCard.serializer()), mapOf("library" to library, "sort" to sort, "cursor" to cursor, "limit" to "100"))
    suspend fun album(id: String) = get("/music/albums/$id", AlbumDetail.serializer())
    suspend fun musicQueue(req: MusicQueueRequest) =
        post("/music/queue", MusicQueue.serializer(), json.encodeToString(MusicQueueRequest.serializer(), req))

    // ---- music playlists ----
    suspend fun musicPlaylists() = get("/music/playlists", MusicPlaylistList.serializer()).items
    suspend fun musicPlaylist(id: String) = get("/music/playlists/$id", MusicPlaylistDetail.serializer())
    suspend fun createMusicPlaylist(name: String, trackIds: List<String>? = null) =
        post("/music/playlists", MusicPlaylistDetail.serializer(), json.encodeToString(NewMusicPlaylist.serializer(), NewMusicPlaylist(name, trackIds)))
    suspend fun renameMusicPlaylist(id: String, name: String) =
        call("PATCH", "/music/playlists/$id", emptyMap(), json.encodeToString(RenameMusicPlaylist.serializer(), RenameMusicPlaylist(name))) { json.decodeFromString(MusicPlaylistDetail.serializer(), it) }
    suspend fun deleteMusicPlaylist(id: String) = call("DELETE", "/music/playlists/$id") { }
    suspend fun addToMusicPlaylist(id: String, trackIds: List<String>) =
        post("/music/playlists/$id/tracks", MusicPlaylistDetail.serializer(), json.encodeToString(MusicTrackIds.serializer(), MusicTrackIds(trackIds)))
    suspend fun removeFromMusicPlaylist(id: String, itemId: String) = call("DELETE", "/music/playlists/$id/tracks/$itemId") { }
    suspend fun reorderMusicPlaylist(id: String, itemIds: List<String>) =
        call("PUT", "/music/playlists/$id/order", emptyMap(), json.encodeToString(MusicItemOrder.serializer(), MusicItemOrder(itemIds))) { json.decodeFromString(MusicPlaylistDetail.serializer(), it) }

    // ---- photos ----
    suspend fun photos(library: String?, cursor: String?) =
        get("/photos", Page.serializer(PhotoCard.serializer()), mapOf("library" to library, "cursor" to cursor, "limit" to "120"))

    // ---- books ----
    /** [q]: titles, authors or series matching it (Search with a books chip on). */
    suspend fun books(library: String?, kind: String?, cursor: String?, q: String? = null) =
        get("/books", Page.serializer(BookCard.serializer()), mapOf("library" to library, "kind" to kind, "cursor" to cursor, "limit" to "100", "q" to q))
    suspend fun booksContinue(library: String?) = get("/books/continue", Page.serializer(BookCard.serializer()), mapOf("library" to library)).items
    suspend fun book(id: String) = get("/books/$id", BookDetail.serializer())
    suspend fun saveBookProgress(id: String, positionMs: Long, percent: Double, finished: Boolean? = null) =
        call("PUT", "/books/$id/progress", body = json.encodeToString(BookProgressBody.serializer(), BookProgressBody(positionMs.toString(), percent, finished))) { }
    /** Where a built-in reader is in a book (`position` is [EpubPosition] text). */
    suspend fun saveReadProgress(id: String, position: String, percent: Double, finished: Boolean) =
        call("PUT", "/books/$id/progress", body = json.encodeToString(BookProgressBody.serializer(), BookProgressBody(position, percent, finished))) { }

    /** Downloads a book's file (`fileUrl` from [BookDetail], rooted at the server) into [dest]. */
    suspend fun downloadBookFile(fileUrl: String, dest: java.io.File) {
        val c = conn()
        val req = Request.Builder().url(c.baseUrl.trimEnd('/') + fileUrl).apply {
            c.token?.let { header("Authorization", "Bearer $it") }
            c.profileId?.let { header("X-Tachyon-Profile", it) }
        }.build()
        val resp = http.newCall(req).await()
        withContext(Dispatchers.IO) {
            resp.use { r ->
                if (!r.isSuccessful) throw ApiException(r.code, "http_${r.code}", "The book could not be downloaded.")
                dest.parentFile?.mkdirs()
                r.body!!.byteStream().use { input -> dest.outputStream().use { input.copyTo(it) } }
            }
        }
    }

    companion object {
        private const val PLAY_TIMEOUT_SECS = 120L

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

/** Request bodies for the profile endpoints, where `null` is meaningful and must be written out. */
object ProfileBodies {
    fun pin(pin: String?, currentPin: String?): String = kotlinx.serialization.json.buildJsonObject {
        put("pin", pin?.let { kotlinx.serialization.json.JsonPrimitive(it) } ?: kotlinx.serialization.json.JsonNull)
        if (!currentPin.isNullOrEmpty()) put("currentPin", kotlinx.serialization.json.JsonPrimitive(currentPin))
    }.toString()

    fun rating(maxRating: String?): String = kotlinx.serialization.json.buildJsonObject {
        put("maxRating", maxRating?.let { kotlinx.serialization.json.JsonPrimitive(it) } ?: kotlinx.serialization.json.JsonNull)
    }.toString()
}
