package dev.tachyon.android

import dev.tachyon.android.data.*
import dev.tachyon.android.ui.PinVm
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class PinVmTest {
    private val res = TachyonJson.decodeFromString(LoginResponse.serializer(), object {}.javaClass.getResource("/fixtures/profile_login.json")!!.readText())
    private val locked = res.profiles[0]
    private val open = res.profiles[1]
    private val calls = mutableListOf<Pair<String, String?>>()
    private val stored = mutableListOf<Pair<String, String>>() // token, profile id
    private var failWith: Exception? = null

    private fun vm() = PinVm(
        select = { id, pin -> calls += id to pin; failWith?.let { throw it }; res },
        onSession = { r, p -> stored += r.token to p.id },
    )

    @Before fun before() { Dispatchers.setMain(UnconfinedTestDispatcher()) }
    @After fun after() { Dispatchers.resetMain() }

    @Test fun profileWithoutPinSwitchesImmediately() {
        val vm = vm()
        vm.pick(open)
        assertEquals(listOf("p2" to null), calls)
        assertEquals(listOf("tok.p2" to "p2"), stored) // profile-bound token replaces the stored one
        assertTrue(vm.done)
    }

    @Test fun pinFlowCollectsDigitsThenSubmits() {
        val vm = vm()
        vm.pick(locked)
        assertEquals(locked, vm.target); assertTrue(calls.isEmpty()); assertFalse(vm.done)
        "12a3".forEach(vm::digit) // non-digits ignored
        assertEquals("123", vm.digits)
        assertFalse(vm.canSubmit)
        vm.submit(); assertTrue(calls.isEmpty()) // too short
        vm.digit('4'); assertTrue(vm.canSubmit)
        vm.backspace(); vm.digit('4')
        vm.submit()
        assertEquals(listOf("p1" to "1234"), calls)
        assertTrue(vm.done); assertNull(vm.error)
        assertEquals("tok.p2" to "p1", stored.single())
    }

    @Test fun lengthIsCappedAtEight() {
        val vm = vm(); vm.pick(locked)
        "1234567890".forEach(vm::digit)
        assertEquals("12345678", vm.digits)
    }

    @Test fun wrongPinShowsErrorAndClears() {
        failWith = ApiException(403, "forbidden", "wrong pin")
        val vm = vm(); vm.pick(locked)
        "0000".forEach(vm::digit); vm.submit()
        assertFalse(vm.done); assertEquals("", vm.digits)
        assertEquals("Wrong PIN, try again", vm.error)
        assertTrue(stored.isEmpty())
        assertEquals(locked, vm.target) // stays on the keypad
        failWith = null
        "1234".forEach(vm::digit); vm.submit()
        assertTrue(vm.done); assertNull(vm.error)
    }

    @Test fun wrongPinCodeIsWrongPin() {
        failWith = ApiException(403, "wrong_pin", "wrong PIN")
        val vm = vm(); vm.pick(locked); "0000".forEach(vm::digit); vm.submit()
        assertEquals("Wrong PIN, try again", vm.error)
    }

    @Test fun otherRefusalsShowTheServersMessage() {
        failWith = ApiException(403, "forbidden", "this account is look-only")
        val vm = vm(); vm.pick(open)
        assertEquals("This account is look-only", vm.error)
        assertNull(vm.target)
    }

    @Test fun pinRequiredCode() {
        failWith = ApiException(403, "pin_required", "this profile needs its PIN")
        val vm = vm(); vm.pick(locked); "1234".forEach(vm::digit); vm.submit()
        assertEquals("This profile needs its PIN", vm.error)
    }

    @Test fun networkErrorsAreFriendlyAndCancelGoesBack() {
        failWith = java.net.ConnectException("down")
        val vm = vm(); vm.pick(open)
        assertEquals("Can't reach the server.", vm.error)
        assertNull(vm.target) // a PIN-less pick falls back to the picker
        vm.pick(locked); vm.digit('1'); vm.cancel()
        assertNull(vm.target); assertEquals("", vm.digits)
    }
}
