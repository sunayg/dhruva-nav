// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.app.Application
import android.os.Handler
import android.os.Looper
import org.dhruvanav.dhruva.plugins.PluginHostShim

/**
 * The app's Application. Android makes one in every process of the app,
 * and the plugin host services run in processes of their own (`:pluginhost`,
 * `:pluginhost2`, `:jitprobe`; isolated, no permissions): there it must do
 * nothing, so a host starts no app code and loads no app library.
 *
 * In the main process: Android may have started it without the user (a
 * sticky service restart, the foreground task plugin's restart alarm, a
 * boot or update broadcast, a notification action). If MainActivity has not
 * opened within [WatchGuard.GRACE_MS], the app's engine is not running, so
 * nothing is watching: an armed watch raises the "Tap to resume" alarm. This
 * holds whether or not Android let the location service start again.
 */
class DhruvaApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        // The main process is the one named after the package.
        if (Application.getProcessName() != packageName) return
        PluginHostShim.install(this)
        Handler(Looper.getMainLooper()).postDelayed(
            { WatchGuard.check(this, "process start") },
            WatchGuard.GRACE_MS,
        )
    }
}
