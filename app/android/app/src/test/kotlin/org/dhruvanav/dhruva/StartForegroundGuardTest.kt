// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Plain JUnit (no Robolectric): the guard is pure Kotlin. */
class StartForegroundGuardTest {
    /** Stands in for ForegroundServiceStartNotAllowedException (API 31), an IllegalStateException. */
    private class NotAllowed(msg: String) : IllegalStateException(msg)

    private fun refusedBy(e: Throwable): Pair<Boolean, List<String>> {
        val told = mutableListOf<String>()
        val ok = startForegroundGuarded(start = { throw e }, onRefused = { told.add(it) })
        return ok to told
    }

    @Test fun startedOk() {
        var ran = false
        val told = mutableListOf<String>()
        val ok = startForegroundGuarded(start = { ran = true }, onRefused = { told.add(it) })
        assertTrue(ok)
        assertTrue(ran)
        assertTrue(told.isEmpty())
    }

    @Test fun notAllowedIsReportedNotThrown() {
        val (ok, told) = refusedBy(NotAllowed("app is in the background"))
        assertFalse(ok)
        assertEquals(1, told.size)
        assertTrue(told[0].contains("app is in the background"))
    }

    @Test fun securityExceptionIsReportedNotThrown() {
        val (ok, told) = refusedBy(SecurityException("missing FOREGROUND_SERVICE_DATA_SYNC"))
        assertFalse(ok)
        assertEquals(1, told.size)
        assertTrue(told[0].contains("FOREGROUND_SERVICE_DATA_SYNC"))
    }

    @Test fun illegalStateIsReportedNotThrown() {
        val (ok, told) = refusedBy(IllegalStateException())
        assertFalse(ok)
        assertEquals(1, told.size)
        assertTrue(told[0].isNotEmpty())
    }

    @Test fun otherErrorsAreNotHidden() {
        // Only the refusals are caught: a bug elsewhere still shows.
        var thrown = false
        try {
            startForegroundGuarded(start = { throw IllegalArgumentException("bug") }, onRefused = {})
        } catch (e: IllegalArgumentException) {
            thrown = true
        }
        assertTrue(thrown)
    }
}
