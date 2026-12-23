// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Issue #79: when the app is gone (killed, rebooted, updated) and Android
 * will not let the anchor watch's location service start again from the
 * background, an armed watch must sound an alarm and offer "Tap to resume",
 * never stay silent.
 */
class WatchGuardTest {
    @Test
    fun armed_anchor_with_the_app_gone_raises_the_resume_alarm() {
        val a = WatchGuard.resumeAlarm(setOf("anchor"), appOpened = false)!!
        assertEquals("ANCHOR WATCH STOPPED", a.title)
        assertEquals("Tap to resume anchor watch", a.body)
        assertEquals("anchor_watch_stopped", a.channelId)
    }

    @Test
    fun mob_uses_its_own_channel_and_says_so() {
        val m = WatchGuard.resumeAlarm(setOf("mob"), appOpened = false)!!
        assertEquals("mob_watch_stopped_v1", m.channelId)
        assertTrue(m.title.startsWith("MOB WATCH STOPPED"))
        assertEquals("Tap to resume the MOB watch", m.body)
        val both = WatchGuard.resumeAlarm(setOf("mob", "anchor"), appOpened = false)!!
        assertEquals("mob_watch_stopped_v1", both.channelId)
        assertEquals("Tap to resume the MOB and anchor watch", both.body)
    }

    @Test
    fun nothing_watched_is_silent() {
        assertNull(WatchGuard.resumeAlarm(emptySet(), appOpened = false))
    }

    @Test
    fun app_opened_in_this_process_is_silent() {
        // The app itself is watching (or restoring the watch): no alarm.
        assertNull(WatchGuard.resumeAlarm(setOf("anchor"), appOpened = true))
    }

    @Test
    fun unknown_names_are_dropped_but_known_ones_still_sound() {
        assertEquals(setOf("anchor"), WatchGuard.known(setOf("anchor", "x")))
        assertNull(WatchGuard.resumeAlarm(WatchGuard.known(setOf("x")), appOpened = false))
    }

    @Test
    fun an_unreadable_guard_counts_as_watched() {
        // Fail safe: a guard that cannot be read may hide an armed watch.
        assertEquals(setOf("anchor"), WatchGuard.known(null, readFailed = true))
        assertEquals(emptySet<String>(), WatchGuard.known(null, readFailed = false))
    }
}
