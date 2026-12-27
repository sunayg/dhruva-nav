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

    @Test fun endNoticeDone() {
        assertEquals(
            "Charts imported: set173" to "31,663 files, 3.0 GB",
            importEndNotice("done", "set173", "31,663 files, 3.0 GB", false),
        )
    }

    @Test fun endNoticeCancelledIsNone() {
        assertEquals(null, importEndNotice("cancelled", "set173", "", false))
    }

    @Test fun endNoticeStoppedNamesWhy() {
        assertEquals(
            "Import stopped: set173" to "a.kap: disk full. Open Dhruva to resume.",
            importEndNotice("stopped\ta.kap: disk full", "set173", "", false),
        )
    }

    @Test fun endNoticeTimeLimitAfterTimeout() {
        assertEquals(
            "Import stopped: set173" to "Android's 6-hour limit. Open Dhruva to resume.",
            importEndNotice("stopped", "set173", "", true),
        )
        assertEquals(
            "Import stopped: set173" to "Open Dhruva to resume.",
            importEndNotice("stopped", "set173", "", false),
        )
    }
}
