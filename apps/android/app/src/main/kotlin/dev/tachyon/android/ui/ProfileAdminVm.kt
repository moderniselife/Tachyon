package dev.tachyon.android.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.tachyon.android.data.ApiException
import dev.tachyon.android.data.Profile
import dev.tachyon.android.data.friendly
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

enum class PinAction { Set, Change, Remove }
enum class PinStep { Current, New, Confirm }

/**
 * Settings -> Profiles: set, change and remove a profile PIN and set its rating limit
 * (PUT /profiles/{id}/pin and /rating). Plain suspend lambdas keep it free of Android and network code.
 * The server decides who may do what: a limited profile gets 403 and its message is shown as is.
 */
class ProfileAdminVm(
    private val putPin: suspend (profileId: String, pin: String?, currentPin: String?) -> Unit,
    private val putRating: suspend (profileId: String, maxRating: String?) -> Unit,
    private val refresh: suspend () -> Unit,
    /** Name, colour, icon: null = unchanged; an empty icon goes back to the first letter. */
    private val putEdit: suspend (profileId: String, name: String?, color: String?, icon: String?) -> Unit = { _, _, _, _ -> },
) : ViewModel() {
    var target by mutableStateOf<Profile?>(null); private set
    var action by mutableStateOf(PinAction.Set); private set
    var step by mutableStateOf(PinStep.New); private set
    var digits by mutableStateOf(""); private set
    var error by mutableStateOf<String?>(null); private set
    var message by mutableStateOf<String?>(null); private set
    var busy by mutableStateOf(false); private set
    var ratingTarget by mutableStateOf<Profile?>(null); private set
    var renameTarget by mutableStateOf<Profile?>(null); private set
    var renameText by mutableStateOf(""); private set
    var renameColor by mutableStateOf(""); private set
    var renameIcon by mutableStateOf(""); private set

    private var currentPin: String? = null
    private var newPin = ""
    private var askCurrent = true

    val padOpen: Boolean get() = target != null

    val canSubmit: Boolean get() = !busy && digits.length >= MIN_LEN

    val title: String get() {
        val name = target?.name.orEmpty()
        return when (step) {
            PinStep.Current -> "Current PIN for $name"
            PinStep.New -> "New PIN for $name"
            PinStep.Confirm -> "Repeat the new PIN"
        }
    }

    /**
     * [skipCurrent] is true when the caller is an admin on an unrestricted profile, who does not need to
     * give the current PIN; if the server asks for it anyway the Current step comes back.
     */
    fun startPin(p: Profile, action: PinAction, skipCurrent: Boolean) {
        this.action = action; target = p; digits = ""; error = null; message = null
        currentPin = null; newPin = ""
        askCurrent = p.hasPin && !skipCurrent
        step = if (askCurrent) PinStep.Current else PinStep.New
        if (action == PinAction.Remove && !askCurrent) apply()
    }

    fun digit(d: Char) {
        if (busy || !d.isDigit() || digits.length >= MAX_LEN) return
        digits += d; error = null
    }

    fun backspace() { if (!busy && digits.isNotEmpty()) { digits = digits.dropLast(1); error = null } }

    fun cancel() { target = null; ratingTarget = null; digits = ""; error = null; currentPin = null; newPin = "" }

    /** The OK key: moves to the next step, and sends the change on the last one. */
    fun submit() {
        if (!canSubmit || target == null) return
        when (step) {
            PinStep.Current -> {
                currentPin = digits; digits = ""
                if (action == PinAction.Remove) apply() else step = PinStep.New
            }
            PinStep.New -> { newPin = digits; digits = ""; step = PinStep.Confirm }
            PinStep.Confirm -> {
                if (digits != newPin) { digits = ""; newPin = ""; step = PinStep.New; error = "The PINs did not match, try again" }
                else apply()
            }
        }
    }

    private fun apply() {
        val p = target ?: return
        val pin = if (action == PinAction.Remove) null else newPin
        val current = currentPin
        viewModelScope.launch {
            busy = true; error = null
            try {
                putPin(p.id, pin, current)
                val done = when (action) { PinAction.Set -> "PIN set"; PinAction.Change -> "PIN changed"; PinAction.Remove -> "PIN removed" }
                message = "$done for ${p.name}"
                target = null; digits = ""; currentPin = null; newPin = ""
                runCatching { refresh() }
            } catch (e: CancellationException) {
                throw e
            } catch (e: ApiException) {
                digits = ""; newPin = ""
                if (e.status == 403 && p.hasPin && current == null && !askCurrent) {
                    // Not allowed to skip the current PIN after all.
                    askCurrent = true; step = PinStep.Current
                } else {
                    currentPin = null
                    step = if (askCurrent) PinStep.Current else PinStep.New
                }
                error = if (e.status == 403) e.message else friendly(e)
            } catch (e: Exception) {
                digits = ""; currentPin = null; newPin = ""
                step = if (askCurrent) PinStep.Current else PinStep.New
                error = friendly(e)
            } finally { busy = false }
        }
    }

    fun chooseRating(p: Profile) { ratingTarget = p; error = null; message = null }

    /** [maxRating] null removes the limit. */
    fun setRating(p: Profile, maxRating: String?) {
        viewModelScope.launch {
            busy = true; error = null; message = null
            try {
                putRating(p.id, maxRating)
                message = if (maxRating == null) "No rating limit for ${p.name}" else "${p.name} is limited to $maxRating"
                ratingTarget = null
                runCatching { refresh() }
            } catch (e: CancellationException) {
                throw e
            } catch (e: ApiException) {
                ratingTarget = null
                error = if (e.status == 403) e.message else friendly(e)
            } catch (e: Exception) {
                ratingTarget = null
                error = friendly(e)
            } finally { busy = false }
        }
    }

    fun dismissRating() { ratingTarget = null }

    /** Edit profile: rename one of the account's profiles. Only the profile's name changes. */
    fun startRename(p: Profile) { renameTarget = p; renameText = p.name; renameColor = p.color ?: ""; renameIcon = p.icon ?: ""; error = null; message = null }

    fun editRename(text: String) { renameText = text.take(40) }

    fun pickColor(c: String) { renameColor = c }

    fun pickIcon(i: String) { renameIcon = i }

    val canRename: Boolean get() = !busy && renameTarget != null && renameText.trim().let {
        it.isNotEmpty() && (it != renameTarget?.name || renameColor != (renameTarget?.color ?: "") || renameIcon != (renameTarget?.icon ?: ""))
    }

    fun saveRename() {
        val p = renameTarget ?: return
        val name = renameText.trim()
        if (!canRename) return
        viewModelScope.launch {
            busy = true; error = null; message = null
            try {
                putEdit(
                    p.id,
                    name.takeIf { it != p.name },
                    renameColor.takeIf { it != (p.color ?: "") },
                    renameIcon.takeIf { it != (p.icon ?: "") },
                )
                message = if (name != p.name) "Renamed to $name" else "Saved"
                renameTarget = null
                runCatching { refresh() }
            } catch (e: CancellationException) {
                throw e
            } catch (e: ApiException) {
                renameTarget = null
                error = if (e.status == 403 || e.status == 409) e.message else friendly(e)
            } catch (e: Exception) {
                renameTarget = null
                error = friendly(e)
            } finally { busy = false }
        }
    }

    fun dismissRename() { renameTarget = null }

    companion object {
        const val MIN_LEN = 4
        const val MAX_LEN = 8
        /** Ratings offered in the picker, most permissive first; null (no limit) comes first. */
        val RATINGS = listOf<String?>(null, "G", "PG", "PG-13", "R")
    }
}
