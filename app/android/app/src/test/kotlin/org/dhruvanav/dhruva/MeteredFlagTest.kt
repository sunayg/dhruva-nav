// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * No network at all is not mobile data, although Android's
 * `isActiveNetworkMetered` says true then.
 */
class MeteredFlagTest {
    @Test
    fun no_network_has_no_flag() {
        assertNull(MeteredFlag.of(hasNetwork = false, metered = true))
        assertEquals(true, MeteredFlag.of(hasNetwork = true, metered = true))
        assertEquals(false, MeteredFlag.of(hasNetwork = true, metered = false))
    }

    @Test
    fun only_changes_are_reported() {
        val flag = MeteredFlag()
        flag.reset(false)
        assertFalse(flag.changed(false))
        assertTrue(flag.changed(true))
        assertFalse(flag.changed(true))
    }

    @Test
    fun the_network_after_a_lost_one_is_always_reported() {
        for (metered in listOf(true, false)) {
            val flag = MeteredFlag()
            flag.reset(metered)
            flag.lost()
            assertTrue(flag.changed(metered))
        }
    }

    @Test
    fun the_first_network_after_a_start_offline_is_reported() {
        for (metered in listOf(true, false)) {
            val flag = MeteredFlag()
            flag.reset(MeteredFlag.of(hasNetwork = false, metered = true))
            assertTrue(flag.changed(metered))
        }
    }
}
