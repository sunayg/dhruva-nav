// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.app.Application
import org.dhruvanav.dhruva.plugins.PluginHostShim

/**
 * The app's Application. Android makes one in every process of the app,
 * and the plugin host services run in processes of their own (`:pluginhost`,
 * `:pluginhost2`, `:jitprobe`; isolated, no permissions): there it must do
 * nothing, so a host starts no app code and loads no app library.
 */
class DhruvaApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        // The main process is the one named after the package.
        if (Application.getProcessName() != packageName) return
        PluginHostShim.install(this)
    }
}
