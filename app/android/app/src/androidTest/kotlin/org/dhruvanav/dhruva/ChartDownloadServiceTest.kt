// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import androidx.test.platform.app.InstrumentationRegistry
import java.io.FileInputStream
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test

/**
 * The chart download service on a real Android (Firebase Test Lab). The
 * test runs in the app's process: if the service crashed the app (for
 * example "Context.startForegroundService() did not then call
 * Service.startForeground()"), the instrumentation run fails as a crash.
 *
 * Run only this class: `--test-targets "class org.dhruvanav.dhruva.ChartDownloadServiceTest"`.
 */
class ChartDownloadServiceTest {
    private val context: Context =
        InstrumentationRegistry.getInstrumentation().targetContext
    private val events = java.util.Collections.synchronizedList(mutableListOf<String>())
    private val latches = mutableMapOf<String, CountDownLatch>()

    private fun shell(cmd: String) {
        val pfd = InstrumentationRegistry.getInstrumentation().uiAutomation.executeShellCommand(cmd)
        // Read to the end so the command has finished.
        FileInputStream(pfd.fileDescriptor).use { it.readBytes() }
        pfd.close()
    }

    @Before fun setUp() {
        for (e in listOf("started", "refused", "stopped-when-started", "destroyed")) {
            latches[e] = CountDownLatch(1)
        }
        ChartDownloadService.testEvents = { e ->
            events.add(e)
            latches[e]?.countDown()
        }
        // The test has no activity on screen. On the battery allow list an
        // app may start a foreground service from the background, as it may
        // after a tap in the real app.
        shell("dumpsys deviceidle whitelist +${context.packageName}")
    }

    @After fun tearDown() {
        ChartDownloadService.stop(context)
        ChartDownloadService.refuseNextStartForTest = false
        ChartDownloadService.testEvents = null
        shell("dumpsys deviceidle whitelist -${context.packageName}")
    }

    private fun startService() {
        try {
            context.startForegroundService(Intent(context, ChartDownloadService::class.java))
        } catch (e: IllegalStateException) {
            // The test's own set-up, not the service.
            fail("Android would not let the test start the service: $e")
        }
    }

    private fun await(event: String, seconds: Long) {
        assertTrue(
            "no \"$event\" within $seconds s; saw $events",
            latches.getValue(event).await(seconds, TimeUnit.SECONDS),
        )
    }

    @Suppress("DEPRECATION") // getRunningServices still lists the app's own services.
    private fun serviceRunning(): Boolean {
        val am = context.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        return am.getRunningServices(100).any {
            it.service.className == ChartDownloadService::class.java.name
        }
    }

    @Test fun refusedStartStopsWithoutCrashing() {
        ChartDownloadService.refuseNextStartForTest = true
        startService()
        await("refused", 10)
        await("destroyed", 10)
        // Past Android's deadline for startForeground (10 s on recent
        // versions; 5 s on older). Nothing should happen in this time: a
        // second "started" would mean the service came back, and a crash
        // ends the test run here.
        assertFalse(
            "the service started after a refusal",
            latches.getValue("started").await(15, TimeUnit.SECONDS),
        )
        assertFalse("the service is still running", serviceRunning())
        assertEquals(listOf("refused", "destroyed"), events.toList())
    }

    @Test fun normalStartThenStop() {
        startService()
        await("started", 10)
        assertTrue("the service is not running", serviceRunning())
        ChartDownloadService.stop(context)
        await("destroyed", 10)
        assertFalse("the service is still running", serviceRunning())
        assertEquals(listOf("started", "destroyed"), events.toList())
    }

    /**
     * `stop` comes before the service has run startForeground: the app's
     * start and stop, back to back on the main thread as the app's channel
     * calls them, with nothing in between. Android would crash the process
     * if the service were stopped before it went foreground; the service
     * waits for its start instead, goes foreground, then stops.
     *
     * Through [ChartDownloadService.start] and [ChartDownloadService.stop]
     * (what MainActivity calls), not a raw `Context.stopService`: a raw
     * stop skips the fix and would test Android's own crash.
     */
    @Test fun stopBeforeStartForegroundStopsWithoutCrashing() {
        var refused: IllegalStateException? = null
        InstrumentationRegistry.getInstrumentation().runOnMainSync {
            try {
                ChartDownloadService.start(context, "Chart downloads")
            } catch (e: IllegalStateException) {
                // The test's own set-up, not the service.
                refused = e
            }
            ChartDownloadService.stop(context)
        }
        refused?.let { fail("Android would not let the test start the service: $it") }
        await("destroyed", 10)
        // Wait past Android's deadline for startForeground (10 s on recent
        // versions; 5 s on older), bounded. A crash ends the test run
        // here; any new event would mean the service came back.
        CountDownLatch(1).await(15, TimeUnit.SECONDS)
        // The process is alive: this code still runs, and the app's
        // context still answers.
        assertEquals(context.packageName, context.applicationContext.packageName)
        assertFalse("the service is still running", serviceRunning())
        assertEquals(listOf("started", "stopped-when-started", "destroyed"), events.toList())
    }

    /**
     * start, stop, start, stop back to back on the main thread. The first
     * stop is held for the pending start; the second start must not let
     * the first instance's onDestroy (or the first start's
     * onStartCommand) release the second stop early. The service ends
     * destroyed, without a crash.
     */
    @Test fun startStopStartStopBackToBackStopsWithoutCrashing() {
        var refused: IllegalStateException? = null
        InstrumentationRegistry.getInstrumentation().runOnMainSync {
            try {
                ChartDownloadService.start(context, "Chart downloads")
                ChartDownloadService.stop(context)
                ChartDownloadService.start(context, "Chart downloads")
            } catch (e: IllegalStateException) {
                // The test's own set-up, not the service.
                refused = e
            }
            ChartDownloadService.stop(context)
        }
        refused?.let { fail("Android would not let the test start the service: $it") }
        await("destroyed", 10)
        // Past Android's deadline for startForeground, bounded. A crash
        // ends the test run here; a second "started" would mean the
        // service came back.
        CountDownLatch(1).await(15, TimeUnit.SECONDS)
        assertEquals(context.packageName, context.applicationContext.packageName)
        assertFalse("the service is still running", serviceRunning())
        assertEquals(listOf("started", "stopped-when-started", "destroyed"), events.toList())
    }

    /**
     * A refused start made through [ChartDownloadService.start] is counted
     * too. Its count must go back to zero, or every later stop would be
     * held and the next service would never end.
     */
    @Test fun refusedCountedStartDoesNotHoldLaterStops() {
        ChartDownloadService.refuseNextStartForTest = true
        var refused: IllegalStateException? = null
        InstrumentationRegistry.getInstrumentation().runOnMainSync {
            try {
                ChartDownloadService.start(context, "Chart downloads")
            } catch (e: IllegalStateException) {
                refused = e
            }
        }
        refused?.let { fail("Android would not let the test start the service: $it") }
        await("refused", 10)
        await("destroyed", 10)
        // Fresh latches for the second run (the service is down now).
        for (e in listOf("started", "destroyed")) latches[e] = CountDownLatch(1)
        InstrumentationRegistry.getInstrumentation().runOnMainSync {
            try {
                ChartDownloadService.start(context, "Chart downloads")
            } catch (e: IllegalStateException) {
                refused = e
            }
        }
        refused?.let { fail("Android would not let the test start the service: $it") }
        await("started", 10)
        ChartDownloadService.stop(context)
        await("destroyed", 10)
        assertFalse("the service is still running", serviceRunning())
        // "started" comes from onCreate, before onStartCommand has counted
        // the start, so the stop above may be held and done there
        // ("stopped-when-started"). Either way is right. Had the refused
        // start's count stayed, the stop would be held for good and
        // "destroyed" would never come.
        assertEquals(
            listOf("refused", "destroyed", "started", "destroyed"),
            events.toList().filter { it != "stopped-when-started" },
        )
    }
}
