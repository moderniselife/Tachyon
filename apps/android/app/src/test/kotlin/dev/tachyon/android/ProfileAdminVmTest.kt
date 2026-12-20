package dev.tachyon.android

import dev.tachyon.android.data.*
import dev.tachyon.android.ui.PinAction
import dev.tachyon.android.ui.PinStep
import dev.tachyon.android.ui.ProfileAdminVm
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test

private fun fx(name: String) = object {}.javaClass.getResource("/fixtures/$name")!!.readText()

@OptIn(ExperimentalCoroutinesApi::class)
class ProfileAdminVmTest {
    private val res = TachyonJson.decodeFromString(LoginResponse.serializer(), fx("profile_login.json"))
    private val locked = res.profiles[0] // hasPin
    private val open = res.profiles[1]   // no PIN, rating PG
    private val pins = mutableListOf<Triple<String, String?, String?>>()
    private val ratings = mutableListOf<Pair<String, String?>>()
    private val names = mutableListOf<Pair<String, String>>()
    private var refreshed = 0
    private val looks = mutableListOf<Triple<String, String?, String?>>()
    private var failWith: Exception? = null

    private fun vm() = ProfileAdminVm(
        putPin = { id, pin, cur -> failWith?.let { throw it }; pins += Triple(id, pin, cur) },
        putRating = { id, r -> failWith?.let { throw it }; ratings += id to r },
        refresh = { refreshed++ },
        putEdit = { id, n, c, i -> failWith?.let { throw it }; names += id to (n ?: ""); looks += Triple(id, c, i) },
    )
    private fun ProfileAdminVm.type(s: String) { s.forEach(::digit) }

    @Before fun before() { Dispatchers.setMain(UnconfinedTestDispatcher()) }
    @After fun after() { Dispatchers.resetMain() }

    @Test fun setPinNeedsNewThenConfirm() {
        val vm = vm()
        vm.startPin(open, PinAction.Set, skipCurrent = false)
        assertEquals(PinStep.New, vm.step) // no current PIN to ask for
        vm.type("123"); vm.submit(); assertEquals(PinStep.New, vm.step) // too short
        vm.digit('4'); vm.submit()
        assertEquals(PinStep.Confirm, vm.step); assertEquals("", vm.digits)
        vm.type("1234"); vm.submit()
        assertEquals(listOf(Triple("p2", "1234", null)), pins)
        assertEquals("PIN set for Kid", vm.message); assertNull(vm.target); assertEquals(1, refreshed)
    }

    @Test fun renamingTrimsAndOnlyChangesTheName() {
        val vm = vm()
        vm.startRename(open)
        assertEquals("Kid", vm.renameText); assertFalse(vm.canRename) // unchanged
        vm.editRename("  Little One "); assertTrue(vm.canRename)
        vm.saveRename()
        assertEquals(listOf("p2" to "Little One"), names)
        assertEquals("Renamed to Little One", vm.message); assertNull(vm.renameTarget); assertEquals(1, refreshed)
    }

    @Test fun pickingAColourAndIconSendsOnlyWhatChanged() {
        val vm = vm()
        vm.startRename(open)
        assertFalse(vm.canRename)
        vm.pickColor("#F472B6"); assertTrue(vm.canRename)
        vm.pickIcon("\uD83D\uDC3C")
        vm.saveRename()
        assertEquals(listOf(Triple("p2", "#F472B6", "\uD83D\uDC3C")), looks)
        assertEquals("" , names.last().second) // the name is left as it was
        assertEquals("Saved", vm.message); assertEquals(1, refreshed)
    }

    @Test fun mismatchStartsOver() {
        val vm = vm(); vm.startPin(open, PinAction.Set, false)
        vm.type("1234"); vm.submit(); vm.type("1235"); vm.submit()
        assertTrue(pins.isEmpty()); assertEquals(PinStep.New, vm.step); assertEquals("The PINs did not match, try again", vm.error)
    }

    @Test fun changeNeedsCurrentPinFirst() {
        val vm = vm(); vm.startPin(locked, PinAction.Change, skipCurrent = false)
        assertEquals(PinStep.Current, vm.step)
        vm.type("1111"); vm.submit(); assertEquals(PinStep.New, vm.step)
        vm.type("2222"); vm.submit(); vm.type("2222"); vm.submit()
        assertEquals(listOf(Triple("p1", "2222", "1111")), pins)
        assertEquals("PIN changed for Joe", vm.message)
    }

    @Test fun removeSendsNullPinWithCurrentPin() {
        val vm = vm(); vm.startPin(locked, PinAction.Remove, false)
        vm.type("1111"); vm.submit()
        assertEquals(listOf(Triple("p1", null, "1111")), pins)
        assertEquals("PIN removed for Joe", vm.message)
    }

    @Test fun unrestrictedAdminSkipsCurrentPin() {
        val vm = vm(); vm.startPin(locked, PinAction.Remove, skipCurrent = true)
        assertEquals(listOf(Triple("p1", null, null as String?)), pins) // sent straight away
        val change = vm(); change.startPin(locked, PinAction.Change, skipCurrent = true)
        assertEquals(PinStep.New, change.step)
    }

    @Test fun forbiddenShowsServerMessageAndRestartsThePad() {
        val msg = "profiles with a rating limit can't change PINs"
        failWith = ApiException(403, "forbidden", msg)
        val vm = vm(); vm.startPin(locked, PinAction.Change, false)
        vm.type("0000"); vm.submit(); vm.type("5555"); vm.submit(); vm.type("5555"); vm.submit()
        assertEquals(msg, vm.error)
        assertTrue(pins.isEmpty()); assertEquals(0, refreshed); assertNull(vm.message)
        assertEquals(locked, vm.target); assertEquals(PinStep.Current, vm.step); assertEquals("", vm.digits)
        failWith = null // right PIN this time
        vm.type("1111"); vm.submit(); vm.type("5555"); vm.submit(); vm.type("5555"); vm.submit()
        assertEquals(listOf(Triple("p1", "5555", "1111")), pins); assertNull(vm.target)
    }

    @Test fun adminSkippingCurrentPinFallsBackToAskingForIt() {
        failWith = ApiException(403, "forbidden", "current PIN required")
        val vm = vm(); vm.startPin(locked, PinAction.Remove, skipCurrent = true)
        assertEquals("current PIN required", vm.error)
        assertEquals(PinStep.Current, vm.step); assertEquals(locked, vm.target)
        failWith = null
        vm.type("1111"); vm.submit()
        assertEquals(listOf(Triple("p1", null, "1111")), pins)
    }

    @Test fun otherErrorsAreFriendly() {
        failWith = java.net.ConnectException("down")
        val vm = vm(); vm.startPin(open, PinAction.Set, false)
        vm.type("1234"); vm.submit(); vm.type("1234"); vm.submit()
        assertEquals("Can't reach the server.", vm.error)
    }

    @Test fun ratingSetAndRemove() {
        val vm = vm(); vm.chooseRating(open); assertEquals(open, vm.ratingTarget)
        vm.setRating(open, "PG-13")
        assertEquals(listOf("p2" to "PG-13"), ratings); assertEquals("Kid is limited to PG-13", vm.message); assertNull(vm.ratingTarget)
        vm.setRating(open, null)
        assertEquals("p2" to null, ratings.last()); assertEquals("No rating limit for Kid", vm.message); assertEquals(2, refreshed)
    }

    @Test fun ratingForbiddenShowsServerMessage() {
        failWith = ApiException(403, "forbidden", "a limited profile can't change ratings")
        val vm = vm(); vm.chooseRating(open); vm.setRating(open, null)
        assertEquals("a limited profile can't change ratings", vm.error)
        assertNull(vm.message); assertNull(vm.ratingTarget); assertEquals(0, refreshed)
    }

    @Test fun cancelClosesThePad() {
        val vm = vm(); vm.startPin(locked, PinAction.Change, false); vm.digit('1'); vm.cancel()
        assertNull(vm.target); assertEquals("", vm.digits)
    }
}
