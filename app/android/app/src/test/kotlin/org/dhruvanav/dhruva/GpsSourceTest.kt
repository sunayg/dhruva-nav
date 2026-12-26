// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * Issue #152: Dhruva reads the chip's own GPS provider, not Android's
 * fused one, and passes unknown speed, bearing and accuracy as -1.0.
 */
class GpsSourceTest {
    @Test
    fun providerIsPlainGps() {
        assertEquals("gps", GpsSource.PROVIDER)
    }

    @Test
    fun noSpeedOrBearingGivesMinusOne() {
        val m = GpsSource.fixMap(
            1766000000000L, 18.92, 72.83,
            hasSpeed = false, speedMs = 0f,
            hasBearing = false, bearingDeg = 0f,
            hasAccuracy = false, accuracyM = 0f,
        )
        assertEquals(-1.0, m["speedMs"])
        assertEquals(-1.0, m["bearingDeg"])
        assertEquals(-1.0, m["accuracyM"])
        assertEquals(1766000000000L, m["timeMs"])
    }

    @Test
    fun knownValuesPassThrough() {
        val m = GpsSource.fixMap(
            1766000000000L, 18.92, 72.83,
            hasSpeed = true, speedMs = 2.5f,
            hasBearing = true, bearingDeg = 90f,
            hasAccuracy = true, accuracyM = 4f,
        )
        assertEquals(18.92, m["lat"])
        assertEquals(72.83, m["lon"])
        assertEquals(2.5, m["speedMs"])
        assertEquals(90.0, m["bearingDeg"])
        assertEquals(4.0, m["accuracyM"])
    }
}
