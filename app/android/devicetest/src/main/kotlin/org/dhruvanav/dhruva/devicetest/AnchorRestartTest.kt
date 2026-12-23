// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva.devicetest

import android.graphics.Rect
import android.os.Build
import android.os.SystemClock
import android.util.Log
import android.view.accessibility.AccessibilityNodeInfo
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.regex.Pattern

/**
 * Issue #79 on a real phone: the app has no background location. Arm the
 * anchor watch (on the simulator: Test Lab phones have no GPS fix), leave
 * the app, end its process the way Android does when memory runs short
 * (SIGKILL), and see what happens next. The watch must never go silent:
 * either it keeps running, or the "Tap to resume anchor watch" alarm comes.
 * Then open the app as the alarm's tap does, and check the watch restores.
 *
 * Needs the app built with --dart-define=DHRUVA_SIM=... and as a debug
 * build (run-as is used to end its process). Every step is logged with the
 * tag DHRUVA_DEVICE and written to files/alarm_device.txt.
 */
@RunWith(AndroidJUnit4::class)
class AnchorRestartTest {
    private val instr = InstrumentationRegistry.getInstrumentation()
    private val device = UiDevice.getInstance(instr)
    private val notes = StringBuilder()

    private fun note(text: String) {
        Log.i(TAG, text)
        notes.append(text).append('\n')
        save()
    }

    private fun save() {
        val dir = instr.context.getExternalFilesDir(null) ?: return
        File(dir, "alarm_device.txt").writeText(notes.toString())
    }

    private fun shell(cmd: String): String {
        val pfd = instr.uiAutomation.executeShellCommand(cmd)
        val out = ByteArrayOutputStream()
        android.os.ParcelFileDescriptor.AutoCloseInputStream(pfd).use { it.copyTo(out) }
        return out.toString()
    }

    private fun pid(): String = shell("pidof $PKG").trim()

    private fun serviceForeground(): Boolean {
        val s = shell("dumpsys activity services $PKG")
        return s.contains("flutter_foreground_task.service.ForegroundService") &&
            s.contains("isForeground=true")
    }

    /**
     * The app's warning notification (id 4102) is up: the guard's "Tap to
     * resume anchor watch" or the watchdog's "ANCHOR WATCH STOPPED". Its
     * text, or null.
     */
    private fun warningShown(): String? {
        val d = shell("dumpsys notification --noredact")
        if (!d.lines().any { it.contains("pkg=$PKG") && it.contains("id=4102") }) return null
        return when {
            d.contains("Tap to resume anchor watch") -> "guard: Tap to resume anchor watch"
            d.contains("Open Dhruva now") -> "watchdog: Open Dhruva now"
            else -> "id 4102"
        }
    }

    /** A Flutter widget by its label (content description) or text. */
    private fun find(label: String, timeoutMs: Long = 30_000): UiObject2? {
        val p = Pattern.compile(".*" + Pattern.quote(label) + ".*", Pattern.DOTALL)
        val selectors: List<BySelector> = listOf(By.desc(p), By.text(p))
        val end = SystemClock.uptimeMillis() + timeoutMs
        while (SystemClock.uptimeMillis() < end) {
            for (s in selectors) device.findObject(s)?.let { return it }
            SystemClock.sleep(500)
        }
        return null
    }

    /** The centre of a node whose tooltip is [label] (Flutter's tooltips). */
    private fun byTooltip(label: String): Pair<Int, Int>? {
        fun walk(n: AccessibilityNodeInfo?): Pair<Int, Int>? {
            if (n == null) return null
            if (Build.VERSION.SDK_INT >= 28 && n.tooltipText?.toString() == label) {
                val r = Rect()
                n.getBoundsInScreen(r)
                return r.centerX() to r.centerY()
            }
            for (i in 0 until n.childCount) walk(n.getChild(i))?.let { return it }
            return null
        }
        return walk(instr.uiAutomation.rootInActiveWindow)
    }

    private fun tap(label: String) {
        val o = find(label, 15_000)
        if (o == null) {
            byTooltip(label)?.let { (x, y) ->
                device.click(x, y)
                device.waitForIdle()
                return
            }
            val dump = ByteArrayOutputStream()
            device.dumpWindowHierarchy(dump)
            note("NOT FOUND: '$label'. Screen:\n$dump")
            throw AssertionError("'$label' not found on screen")
        }
        o.click()
        device.waitForIdle()
    }

    /** Polls [check] every second for up to [ms]; the seconds it took, or null. */
    private fun within(ms: Long, check: () -> Boolean): Long? {
        val start = SystemClock.uptimeMillis()
        while (SystemClock.uptimeMillis() - start < ms) {
            if (check()) return (SystemClock.uptimeMillis() - start) / 1000
            SystemClock.sleep(1000)
        }
        return null
    }

    private fun logcat(): String = shell("logcat -d -v time").lines().filter { l ->
        KEYS.any { l.contains(it) }
    }.takeLast(80).joinToString("\n")

    @Test
    fun armedWatchIsNeverSilentAfterAKill() {
        note("device: ${Build.MANUFACTURER} ${Build.MODEL}, Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT})")
        val pkg = shell("dumpsys package $PKG")
        val bg = pkg.lines().filter { it.contains("BACKGROUND_LOCATION") }.map { it.trim() }
        note("background location in package: ${if (bg.isEmpty()) "none" else bg.joinToString("; ")}")
        assertTrue("the app must not ask for background location", bg.isEmpty())

        for (p in listOf("ACCESS_FINE_LOCATION", "ACCESS_COARSE_LOCATION", "POST_NOTIFICATIONS")) {
            shell("pm grant $PKG android.permission.$p")
        }
        shell("appops set $PKG MANAGE_EXTERNAL_STORAGE allow")
        shell("logcat -c")

        // Arm on the simulator.
        note("start: ${shell("am start -W -n $PKG/.MainActivity").trim().replace('\n', ' ')}")
        tap("Menu")
        tap("Anchor")
        tap("Drop anchor here")
        find("Yes, fixed aboard", 5_000)?.let {
            it.click()
            device.waitForIdle()
        }
        val armedIn = within(30_000) { serviceForeground() }
        note("armed: location service in the foreground after ${armedIn}s")
        assertTrue("the watch's service did not start", armedIn != null)

        // Leave the app with the watch on, then end its process.
        device.pressHome()
        SystemClock.sleep(5_000)
        note("in background: service foreground=${serviceForeground()}")
        val before = pid()
        note("kill -9 pid $before: ${shell("run-as $PKG kill -9 $before").trim()}")
        SystemClock.sleep(1_000)
        note("just after kill: pid='${pid()}'")

        // Watch for up to 60 s: a restart, the service, the alarm. A
        // service that comes back runs only the watchdog, not the engine
        // or GPS: only the alarm counts as not silent.
        var alarmAt: Long? = null
        val start = SystemClock.uptimeMillis()
        var last = ""
        while (SystemClock.uptimeMillis() - start < 60_000) {
            val warning = warningShown()
            val s = "pid='${pid()}' service=${serviceForeground()} alarm=${warning ?: "none"}"
            if (s != last) {
                note("t+${(SystemClock.uptimeMillis() - start) / 1000}s: $s")
                last = s
            }
            if (alarmAt == null && warning != null) alarmAt = (SystemClock.uptimeMillis() - start) / 1000
            SystemClock.sleep(2_000)
        }
        note("logcat after the kill:\n${logcat()}")
        val notif = shell("dumpsys notification --noredact").lines()
            .filter { it.contains("dhruva") && (it.contains("NotificationRecord") || it.contains("channel")) }
            .take(10).joinToString("\n")
        note("notifications:\n$notif")
        note("after 60 s: service foreground=${serviceForeground()}, alarm ${alarmAt}s after the kill")
        assertTrue("silent after a kill: no alarm within 45 s", alarmAt != null && alarmAt <= 45)

        // "Tap to resume": open the app as the alarm's tap does.
        note("resume: ${shell("am start -W -n $PKG/.MainActivity").trim().replace('\n', ' ')}")
        val backIn = within(30_000) { serviceForeground() }
        note("restored: service foreground after ${backIn}s")
        assertTrue("the armed watch did not restore", backIn != null)
        val clearedIn = within(10_000) { warningShown() == null }
        note("alarm cleared after ${clearedIn}s")
        assertTrue("the alarm stayed after the watch restored", warningShown() == null)
        find("Anchor watch on", 5_000)?.let { note("app shows: ${it.contentDescription ?: it.text}") }

        // An app update while armed: Android ends the app and sends
        // MY_PACKAGE_REPLACED, which WatchGuardReceiver handles as it does
        // BOOT_COMPLETED (Test Lab cannot reboot a phone, and the shell may
        // not send BOOT_COMPLETED).
        device.pressHome()
        SystemClock.sleep(3_000)
        val apk = shell("pm path $PKG").lines().first { it.startsWith("package:") }
            .removePrefix("package:").trim()
        shell("cp $apk /data/local/tmp/dhruva-reinstall.apk")
        shell("logcat -c")
        note("reinstall: ${shell("pm install -r /data/local/tmp/dhruva-reinstall.apk").trim()}")
        val updateAlarm = within(45_000) { warningShown() != null }
        note("after the update: alarm after ${updateAlarm}s (${warningShown()}), service foreground=${serviceForeground()}")
        note("logcat after the update:\n${logcat()}")
        assertTrue("silent after an update: no alarm within 45 s", updateAlarm != null)
        note("resume: ${shell("am start -W -n $PKG/.MainActivity").trim().replace('\n', ' ')}")
        val backAgain = within(30_000) { serviceForeground() }
        note("restored after the update: service foreground after ${backAgain}s")
        assertTrue("the armed watch did not restore after the update", backAgain != null)
        note("logcat at the end:\n${logcat()}")
    }

    companion object {
        private const val TAG = "DHRUVA_DEVICE"
        private const val PKG = "org.dhruvanav.dhruva"
        private val KEYS = listOf(
            "DhruvaWatchGuard",
            "ForegroundService",
            "RestartReceiver",
            "SecurityException",
            "ForegroundServiceStartNotAllowed",
            "crashed service",
            "Scheduling restart",
            "org.dhruvanav.dhruva",
        )
    }
}
