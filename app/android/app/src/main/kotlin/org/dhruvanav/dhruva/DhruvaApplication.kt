// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.app.Application
import android.os.Handler
import android.os.Looper

/**
 * Android started the app's process without the user: a sticky service
 * restart, the foreground task plugin's restart alarm, a boot or update
 * broadcast, a notification action. If MainActivity has not opened within
 * [WatchGuard.GRACE_MS], the app's engine is not running, so nothing is
 * watching: an armed watch raises the "Tap to resume" alarm. This holds
 * whether or not Android let the location service start again.
 */
class DhruvaApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        Handler(Looper.getMainLooper()).postDelayed(
            { WatchGuard.check(this, "process start") },
            WatchGuard.GRACE_MS,
        )
    }
}
