// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import org.junit.Assert.assertEquals
import org.junit.Test

/** Plain JUnit: the text under "Importing <set>" in the notification. */
class ImportNotificationTextTest {
    @Test fun percentBytesAndTime() {
        assertEquals(
            "42% · 1.3 of 3.0 GB · about 2 min left",
            importNotificationText(1_260_000_000L, 3_000_000_000L, 120),
        )
    }

    @Test fun noTimeYet() {
        assertEquals(
            "0% · 0 of 3.0 GB",
            importNotificationText(0, 3_000_000_000L, null),
        )
    }

    @Test fun underAMinute() {
        assertEquals(
            "98% · 2.9 of 3.0 GB · less than a minute left",
            importNotificationText(2_940_000_000L, 3_000_000_000L, 40),
        )
    }

    @Test fun megabytesUnderOneGigabyte() {
        assertEquals(
            "50% · 210 of 420 MB · about 1 min left",
            importNotificationText(210_000_000L, 420_000_000L, 60),
        )
    }
}
