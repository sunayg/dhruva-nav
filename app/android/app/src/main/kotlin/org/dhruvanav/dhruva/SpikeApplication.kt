// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.app.Application
import android.os.Build
import java.io.File

/**
 * The app's Application. In the `:pluginhost` process it does nothing, so the
 * isolated host starts no app code.
 */
class SpikeApplication : Application() {
    companion object {
        /** `Application.getProcessName()` is API 28+; read cmdline before that. */
        fun processName(app: Application): String =
            if (Build.VERSION.SDK_INT >= 28) {
                Application.getProcessName()
            } else {
                try {
                    File("/proc/self/cmdline").readText().trim { it == '\u0000' || it == ' ' }
                } catch (e: Exception) {
                    ""
                }
            }
    }

    override fun onCreate() {
        super.onCreate()
        if (processName(this).endsWith(":pluginhost")) return
        // Nothing else to start: the app's own setup lives in MainActivity.
    }
}
