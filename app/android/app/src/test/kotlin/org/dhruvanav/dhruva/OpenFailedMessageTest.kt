// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import org.junit.Assert.assertEquals
import org.junit.Test

/** Plain JUnit: the openFd error says why, and Dart adds the name once. */
class OpenFailedMessageTest {
    @Test fun saysWhyWithoutTheName() {
        val msg = openFailedMessage(java.io.FileNotFoundException("No such file"))
        assertEquals("No such file", msg)
    }

    @Test fun noMessageStillSaysSomething() {
        assertEquals("could not be opened", openFailedMessage(IllegalStateException()))
        assertEquals("could not be opened", openFailedMessage(IllegalStateException(" ")))
    }
}
