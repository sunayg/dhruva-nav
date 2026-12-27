// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import org.junit.Assert.assertEquals
import org.junit.Test

/** Plain JUnit: a card put in or taken out in any way is heard. */
class VolumeActionsTest {
    @Test fun listsMountAndEveryWayOut() {
        assertEquals(
            setOf(
                "android.intent.action.MEDIA_MOUNTED",
                "android.intent.action.MEDIA_UNMOUNTED",
                "android.intent.action.MEDIA_REMOVED",
                "android.intent.action.MEDIA_BAD_REMOVAL",
                "android.intent.action.MEDIA_EJECT",
            ),
            VOLUME_ACTIONS.toSet(),
        )
    }
}
