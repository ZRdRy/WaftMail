package app.waftmail.features.system

import app.waftmail.features.system.AppLock.State
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

/** When the mail is covered, and what happens to what was asked for meanwhile. */
class LockTest {
    private var isOn = true
    private var minutes = 1
    private var isOwner = true
    private var time = 0L
    private var questions = 0

    private fun lock() = AppLock({ isOn }, { minutes }, { questions += 1; isOwner }, { time }, CoroutineScope(Dispatchers.Unconfined))

    private fun AppLock.comeBack() {
        returnsToScreen()
        comesToFront()
    }

    private fun AppLock.opens() = runBlocking { withTimeoutOrNull(2_000) { while (state != State.Open) delay(10) } } != null

    @Test fun `without the lock nothing is covered`() {
        isOn = false
        val lock = lock()
        assertFalse(lock.isCovered)
        lock.leavesScreen()
        time += 3_600_000
        lock.comeBack()
        assertFalse(lock.isCovered)
    }

    @Test fun `it asks when the app starts`() {
        val lock = lock()
        assertEquals(State.Locked, lock.state)
        lock.comeBack()
        assertEquals(State.Recognised, lock.state)
        assert(lock.opens())
    }

    @Test fun `a short time away does not matter`() {
        val lock = lock()
        lock.comeBack()
        assert(lock.opens())
        lock.leavesScreen()
        assertEquals(State.Open, lock.state)
        time += 59_000
        lock.comeBack()
        assertEquals(State.Open, lock.state)
        assertEquals(1, questions)
    }

    @Test fun `after the chosen time it is covered before anything is seen`() {
        val lock = lock()
        lock.comeBack()
        assert(lock.opens())
        lock.leavesScreen()
        time += 60_000
        lock.returnsToScreen()
        assertEquals(State.Locked, lock.state)
        lock.comesToFront()
        assertEquals(2, questions)
        assert(lock.opens())
    }

    @Test fun `at once means at once`() {
        minutes = 0
        val lock = lock()
        lock.comeBack()
        assert(lock.opens())
        lock.leavesScreen()
        assertEquals(State.Locked, lock.state)
    }

    @Test fun `a stranger stays outside`() {
        isOwner = false
        val lock = lock()
        var isShown = false
        lock.whenUnlocked { isShown = true }
        lock.comeBack()
        assertEquals(State.Locked, lock.state)
        assertFalse(lock.isAsking || isShown)
        // It does not ask over and over, only when the app comes back or the button is used.
        lock.comesToFront()
        assertEquals(1, questions)
        lock.leavesScreen()
        lock.comeBack()
        assertEquals(2, questions)
    }

    @Test fun `the last wish is granted once it is open`() {
        val lock = lock()
        lock.comeBack()
        assert(lock.opens())
        val done = mutableListOf<String>()
        lock.whenUnlocked { done += "open" }
        lock.lockNow()
        lock.whenUnlocked { done += "first" }
        lock.whenUnlocked { done += "second" }
        // Locked by hand: it waits for the button.
        lock.comesToFront()
        assertEquals(State.Locked, lock.state)
        assertEquals(listOf("open"), done)
        lock.unlock()
        assertEquals(listOf("open", "second"), done)
        assert(lock.opens())
    }

    @Test fun `a wish from outside waits when the time is up`() {
        val lock = lock()
        lock.comeBack()
        assert(lock.opens())
        lock.leavesScreen()
        time += 61_000
        var isDone = false
        // A notification is opened: Android hands it over before the app is back on the screen.
        lock.whenUnlocked { isDone = true }
        assertFalse(isDone)
        lock.comeBack()
        assert(isDone && lock.opens())
    }
}
