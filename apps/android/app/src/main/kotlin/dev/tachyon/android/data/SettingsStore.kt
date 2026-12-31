package dev.tachyon.android.data

import android.content.Context
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer

private val Context.dataStore by preferencesDataStore("tachyon")

val ACCENTS = listOf(0xFFA8B8FF, 0xFF7FE3CC, 0xFFFFC48A, 0xFFFF9CCB)

/**
 * A server this device knows but is not showing right now, with its own sign-in so switching back needs no new
 * login. The server being used is kept in the plain keys below (so nothing else in the app changed); it joins this
 * list when you switch away from it.
 */
@Serializable
data class SavedServer(
    val url: String,
    val token: String? = null,
    val profileId: String? = null,
    val user: User? = null,
    val profiles: List<Profile> = emptyList(),
) {
    val signedIn get() = !token.isNullOrBlank()
}

data class Settings(
    val serverUrl: String? = null,
    val token: String? = null,
    val profileId: String? = null,
    val accent: Long = ACCENTS[0],
    val user: User? = null,
    val profiles: List<Profile> = emptyList(),
    /** The other servers this device knows (the current one is `serverUrl`). */
    val savedServers: List<SavedServer> = emptyList(),
    /** Turn loud titles down to a common level (PlaySession.loudness). */
    val evenOutVolume: Boolean = true,
    /** Keep 5.1 surround as it is. Null = Automatic (on when the output is an HDMI/ARC link that takes surround), true = On, false = Off (stereo, voices louder). */
    val keepSurround: Boolean? = null,
    /** Keep 5.1 surround as it is (for a receiver or soundbar). Off: the server mixes it down to stereo with the voices louder. */
    /** "Are you still watching?" after this many episodes in a row start by themselves (off: never ask). */
    val askStillWatching: Boolean = true,
    val stillWatchingEpisodes: Int = 3,
    /** Show the Google Cast button in the phone player. */
    val showCast: Boolean = true,
    /** Offline downloads copy only over an unmetered network. */
    val downloadWifiOnly: Boolean = true,
    /** "Who's watching?" each time the app starts (as Plex does). */
    val askProfileOnLaunch: Boolean = true,
    /** Picture quality on this device: auto (the original unless it can't keep up), original, high, medium or low. */
    val quality: String = "auto",
) {
    val signedIn get() = !serverUrl.isNullOrBlank() && !token.isNullOrBlank()
    val profile get() = profiles.firstOrNull { it.id == profileId } ?: profiles.firstOrNull()
    val conn get() = Conn(serverUrl.orEmpty(), token, profileId ?: profiles.firstOrNull()?.id)
}

class SettingsStore(private val context: Context) {
    private object K {
        val server = stringPreferencesKey("server")
        val token = stringPreferencesKey("token")
        val profile = stringPreferencesKey("profile")
        val accent = stringPreferencesKey("accent")
        val user = stringPreferencesKey("user")
        val profiles = stringPreferencesKey("profiles")
        val evenOut = booleanPreferencesKey("even_out_volume")
        val keepSurround = booleanPreferencesKey("keep_surround")
        val askStillWatching = booleanPreferencesKey("ask_still_watching")
        val stillWatchingEpisodes = androidx.datastore.preferences.core.intPreferencesKey("still_watching_episodes")
        val showCast = booleanPreferencesKey("show_cast")
        val wifiOnly = booleanPreferencesKey("download_wifi_only")
        val askProfile = booleanPreferencesKey("ask_profile_on_launch")
        val servers = stringPreferencesKey("servers")
        val quality = stringPreferencesKey("playback_quality")
    }

    private fun androidx.datastore.preferences.core.Preferences.saved(): List<SavedServer> =
        this[K.servers]?.let { runCatching { TachyonJson.decodeFromString(ListSerializer(SavedServer.serializer()), it) }.getOrNull() }.orEmpty()

    private fun androidx.datastore.preferences.core.MutablePreferences.putSaved(list: List<SavedServer>) {
        if (list.isEmpty()) remove(K.servers) else this[K.servers] = TachyonJson.encodeToString(ListSerializer(SavedServer.serializer()), list)
    }

    /** The server in use, as a saved entry (null when none is set). */
    private fun androidx.datastore.preferences.core.Preferences.current(): SavedServer? {
        val url = this[K.server]?.takeIf { it.isNotBlank() } ?: return null
        return SavedServer(
            url, this[K.token], this[K.profile],
            this[K.user]?.let { runCatching { TachyonJson.decodeFromString(User.serializer(), it) }.getOrNull() },
            this[K.profiles]?.let { runCatching { TachyonJson.decodeFromString(ListSerializer(Profile.serializer()), it) }.getOrNull() }.orEmpty(),
        )
    }

    private fun androidx.datastore.preferences.core.MutablePreferences.activate(s: SavedServer?) {
        remove(K.server); remove(K.token); remove(K.profile); remove(K.user); remove(K.profiles)
        if (s == null) return
        this[K.server] = s.url
        s.token?.let { this[K.token] = it }
        s.profileId?.let { this[K.profile] = it }
        s.user?.let { this[K.user] = TachyonJson.encodeToString(User.serializer(), it) }
        if (s.profiles.isNotEmpty()) this[K.profiles] = TachyonJson.encodeToString(ListSerializer(Profile.serializer()), s.profiles)
    }

    /** Puts the server in use on the list (replacing an older entry of the same address). */
    private fun androidx.datastore.preferences.core.MutablePreferences.parkCurrent() {
        val cur = current() ?: return
        putSaved(saved().filter { it.url != cur.url } + cur)
    }

    /** Switch to a server on the list: the one in use goes on the list with its sign-in, this one's sign-in comes back. */
    suspend fun switchServer(url: String) {
        context.dataStore.edit {
            val target = it.saved().firstOrNull { s -> s.url == url } ?: return@edit
            it.parkCurrent()
            it.putSaved(it.saved().filter { s -> s.url != url })
            it.activate(target)
        }
    }

    /** "Add a server": the one in use goes on the list and the connect screen opens. */
    suspend fun addServer() = context.dataStore.edit { it.parkCurrent(); it.activate(null) }

    /** Removes a server and its sign-in from this device: the one in use (then the connect screen opens), or one on the list. */
    suspend fun removeServer(url: String) = context.dataStore.edit {
        if (it[K.server] == url) it.activate(null)
        it.putSaved(it.saved().filter { s -> s.url != url })
    }

    /** The account an invite made on [url]: the server in use goes on the list, this one becomes the one in use. */
    suspend fun joinServer(url: String, res: LoginResponse) = context.dataStore.edit {
        it.parkCurrent()
        it.putSaved(it.saved().filter { s -> s.url != url })
        it.activate(SavedServer(url, res.token, null, res.user, res.profiles))
    }

    val flow: Flow<Settings> = context.dataStore.data.map { p ->
        Settings(
            serverUrl = p[K.server],
            token = p[K.token],
            profileId = p[K.profile],
            accent = p[K.accent]?.toLongOrNull() ?: ACCENTS[0],
            user = p[K.user]?.let { runCatching { TachyonJson.decodeFromString(User.serializer(), it) }.getOrNull() },
            profiles = p[K.profiles]?.let { runCatching { TachyonJson.decodeFromString(ListSerializer(Profile.serializer()), it) }.getOrNull() }.orEmpty(),
            savedServers = p.saved(),
            evenOutVolume = p[K.evenOut] ?: true,
            keepSurround = p[K.keepSurround],
            askStillWatching = p[K.askStillWatching] ?: true,
            stillWatchingEpisodes = dev.tachyon.android.util.StillWatching.valid(p[K.stillWatchingEpisodes] ?: dev.tachyon.android.util.StillWatching.DEFAULT),
            showCast = p[K.showCast] ?: true,
            downloadWifiOnly = p[K.wifiOnly] ?: true,
            askProfileOnLaunch = p[K.askProfile] ?: true,
            quality = QualityLogic.parse(p[K.quality]),
        )
    }

    /** A server picked on the connect screen. If it is one already on the list, its sign-in comes back. */
    suspend fun setServer(url: String) = context.dataStore.edit {
        val known = it.saved().firstOrNull { s -> s.url == url }
        if (known != null) { it.putSaved(it.saved().filter { s -> s.url != url }); it.activate(known) } else it[K.server] = url
    }

    suspend fun setLogin(res: LoginResponse) = context.dataStore.edit {
        it[K.token] = res.token
        it[K.user] = TachyonJson.encodeToString(User.serializer(), res.user)
        it[K.profiles] = TachyonJson.encodeToString(ListSerializer(Profile.serializer()), res.profiles)
        it.remove(K.profile)
    }

    /** POST /auth/profile result: the profile-bound token replaces the stored one. */
    suspend fun setProfileSession(res: LoginResponse, profileId: String) = context.dataStore.edit {
        it[K.token] = res.token
        it[K.user] = TachyonJson.encodeToString(User.serializer(), res.user)
        it[K.profiles] = TachyonJson.encodeToString(ListSerializer(Profile.serializer()), res.profiles)
        it[K.profile] = profileId
    }

    suspend fun refreshAccount(res: LoginResponse) = context.dataStore.edit {
        it[K.user] = TachyonJson.encodeToString(User.serializer(), res.user)
        it[K.profiles] = TachyonJson.encodeToString(ListSerializer(Profile.serializer()), res.profiles)
    }

    suspend fun setProfile(id: String) = context.dataStore.edit { it[K.profile] = id }
    suspend fun setAccent(argb: Long) = context.dataStore.edit { it[K.accent] = argb.toString() }
    suspend fun setEvenOutVolume(on: Boolean) = context.dataStore.edit { it[K.evenOut] = on }
    suspend fun setKeepSurround(on: Boolean?) = context.dataStore.edit { if (on == null) it.remove(K.keepSurround) else it[K.keepSurround] = on }
    suspend fun setAskStillWatching(on: Boolean) = context.dataStore.edit { it[K.askStillWatching] = on }
    suspend fun setStillWatchingEpisodes(n: Int) = context.dataStore.edit { it[K.stillWatchingEpisodes] = n }
    suspend fun setShowCast(on: Boolean) = context.dataStore.edit { it[K.showCast] = on }
    suspend fun setDownloadWifiOnly(on: Boolean) = context.dataStore.edit { it[K.wifiOnly] = on }
    suspend fun setAskProfileOnLaunch(on: Boolean) = context.dataStore.edit { it[K.askProfile] = on }
    suspend fun setQuality(q: String) = context.dataStore.edit { it[K.quality] = QualityLogic.parse(q) }

    suspend fun signOut() = context.dataStore.edit {
        it.remove(K.token); it.remove(K.profile); it.remove(K.user); it.remove(K.profiles)
    }

    suspend fun clearServer() = context.dataStore.edit {
        it.remove(K.server); it.remove(K.token); it.remove(K.profile); it.remove(K.user); it.remove(K.profiles)
    }
}
