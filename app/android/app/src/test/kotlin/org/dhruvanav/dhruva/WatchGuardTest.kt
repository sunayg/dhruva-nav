// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Issue #79: when the app is gone (killed, rebooted, updated) while a MOB
 * is on, the MOB must sound an alarm and offer "Tap to resume", never stay
 * silent. The anchor watch does not run on Android (#86), so the guard
 * only knows the MOB.
 */
class WatchGuardTest {
    @Test
    fun mob_with_the_app_gone_raises_the_resume_alarm() {
        val m = WatchGuard.resumeAlarm(setOf("mob"), appOpened = false)!!
        assertEquals("mob_watch_stopped_v1", m.channelId)
        assertTrue(m.title.startsWith("MOB WATCH STOPPED"))
        assertEquals("Tap to resume the MOB watch", m.body)
    }

    @Test
    fun anchor_is_not_guarded_on_android() {
        assertEquals(emptySet<String>(), WatchGuard.known(setOf("anchor")))
        assertNull(WatchGuard.resumeAlarm(WatchGuard.known(setOf("anchor")), appOpened = false))
        assertEquals(setOf("mob"), WatchGuard.known(setOf("anchor", "mob")))
    }

    @Test
    fun nothing_watched_is_silent() {
        assertNull(WatchGuard.resumeAlarm(emptySet(), appOpened = false))
    }

    @Test
    fun app_opened_in_this_process_is_silent() {
        // The app itself is watching (or restoring the MOB): no alarm.
        assertNull(WatchGuard.resumeAlarm(setOf("mob"), appOpened = true))
    }

    @Test
    fun unknown_names_are_dropped() {
        assertNull(WatchGuard.resumeAlarm(WatchGuard.known(setOf("x")), appOpened = false))
    }

    @Test
    fun an_unreadable_guard_counts_as_a_mob() {
        // Fail safe: a guard that cannot be read may hide a MOB.
        assertEquals(setOf("mob"), WatchGuard.known(null, readFailed = true))
        assertEquals(emptySet<String>(), WatchGuard.known(null, readFailed = false))
        assertTrue(WatchGuard.resumeAlarm(WatchGuard.known(null, readFailed = true), appOpened = false) != null)
    }
}
