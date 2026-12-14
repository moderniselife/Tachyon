package dev.tachyon.android.data

import android.content.Context
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import kotlinx.serialization.builtins.ListSerializer

private val Context.dataStore by preferencesDataStore("tachyon")

val ACCENTS = listOf(0xFFA8B8FF, 0xFF7FE3CC, 0xFFFFC48A, 0xFFFF9CCB)

data class Settings(
    val serverUrl: String? = null,
    val token: String? = null,
    val profileId: String? = null,
    val accent: Long = ACCENTS[0],
    val user: User? = null,
    val profiles: List<Profile> = emptyList(),
    /** Turn loud titles down to a common level (PlaySession.loudness). */
    val evenOutVolume: Boolean = true,
    /** Show the Google Cast button in the phone player. */
    val showCast: Boolean = true,
    /** Offline downloads copy only over an unmetered network. */
    val downloadWifiOnly: Boolean = true,
    /** "Who's watching?" each time the app starts (as Plex does). */
    val askProfileOnLaunch: Boolean = true,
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
        val showCast = booleanPreferencesKey("show_cast")
        val wifiOnly = booleanPreferencesKey("download_wifi_only")
        val askProfile = booleanPreferencesKey("ask_profile_on_launch")
    }

    val flow: Flow<Settings> = context.dataStore.data.map { p ->
        Settings(
            serverUrl = p[K.server],
            token = p[K.token],
            profileId = p[K.profile],
            accent = p[K.accent]?.toLongOrNull() ?: ACCENTS[0],
            user = p[K.user]?.let { runCatching { TachyonJson.decodeFromString(User.serializer(), it) }.getOrNull() },
            profiles = p[K.profiles]?.let { runCatching { TachyonJson.decodeFromString(ListSerializer(Profile.serializer()), it) }.getOrNull() }.orEmpty(),
            evenOutVolume = p[K.evenOut] ?: true,
            showCast = p[K.showCast] ?: true,
            downloadWifiOnly = p[K.wifiOnly] ?: true,
            askProfileOnLaunch = p[K.askProfile] ?: true,
        )
    }

    suspend fun setServer(url: String) = context.dataStore.edit { it[K.server] = url }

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
    suspend fun setShowCast(on: Boolean) = context.dataStore.edit { it[K.showCast] = on }
    suspend fun setDownloadWifiOnly(on: Boolean) = context.dataStore.edit { it[K.wifiOnly] = on }
    suspend fun setAskProfileOnLaunch(on: Boolean) = context.dataStore.edit { it[K.askProfile] = on }

    suspend fun signOut() = context.dataStore.edit {
        it.remove(K.token); it.remove(K.profile); it.remove(K.user); it.remove(K.profiles)
    }

    suspend fun clearServer() = context.dataStore.edit {
        it.remove(K.server); it.remove(K.token); it.remove(K.profile); it.remove(K.user); it.remove(K.profiles)
    }
}
