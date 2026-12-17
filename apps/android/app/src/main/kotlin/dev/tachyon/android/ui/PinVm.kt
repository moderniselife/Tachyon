package dev.tachyon.android.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.tachyon.android.data.ApiException
import dev.tachyon.android.data.LoginResponse
import dev.tachyon.android.data.Profile
import dev.tachyon.android.data.friendly
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/**
 * Profile switching with optional PIN entry. [select] is POST /auth/profile and [onSession] stores the
 * profile-bound token it returns, so this class has no Android or network dependency and is unit-tested.
 */
class PinVm(
    private val select: suspend (profileId: String, pin: String?) -> LoginResponse,
    private val onSession: suspend (LoginResponse, Profile) -> Unit,
) : ViewModel() {
    var target by mutableStateOf<Profile?>(null); private set
    var digits by mutableStateOf(""); private set
    var error by mutableStateOf<String?>(null); private set
    var busy by mutableStateOf(false); private set
    var done by mutableStateOf(false); private set

    /** A profile without a PIN switches straight away; one with a PIN opens the keypad. */
    fun pick(p: Profile) {
        error = null; digits = ""
        if (p.hasPin) target = p else { target = p; submit() }
    }

    fun digit(d: Char) {
        if (busy || !d.isDigit() || digits.length >= MAX_LEN) return
        digits += d; error = null
    }

    fun backspace() { if (!busy && digits.isNotEmpty()) { digits = digits.dropLast(1); error = null } }

    fun cancel() { target = null; digits = ""; error = null }

    val canSubmit: Boolean get() = !busy && (target?.hasPin != true || digits.length >= MIN_LEN)

    fun submit() {
        val p = target ?: return
        if (!canSubmit) return
        viewModelScope.launch {
            busy = true; error = null
            try {
                val res = select(p.id, digits.takeIf { p.hasPin })
                onSession(res, p)
                done = true
            } catch (e: CancellationException) {
                throw e
            } catch (e: ApiException) {
                digits = ""
                error = when {
                    e.code == "pin_required" -> "This profile needs its PIN"
                    // the server's own words for any other refusal; "Wrong PIN" only when the PIN really was wrong
                    isWrongPin(e) -> "Wrong PIN, try again"
                    e.status == 403 -> e.message?.takeIf { it.isNotBlank() }?.replaceFirstChar { it.uppercase() } ?: friendly(e)
                    else -> friendly(e)
                }
                if (!p.hasPin) target = null
            } catch (e: Exception) {
                error = friendly(e)
                if (!p.hasPin) target = null
            } finally { busy = false }
        }
    }

    companion object {
        const val MIN_LEN = 4; const val MAX_LEN = 8
        /** The server's `wrong_pin` code (older servers: a 403 saying "wrong PIN"). */
        fun isWrongPin(e: ApiException) = e.status == 403 && (e.code == "wrong_pin" || e.message?.trim().equals("wrong pin", ignoreCase = true))
    }
}
