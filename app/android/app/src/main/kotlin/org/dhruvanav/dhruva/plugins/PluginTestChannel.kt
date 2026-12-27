// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva.plugins

import android.content.Context
import android.content.pm.ApplicationInfo
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

/**
 * Hooks for `integration_test/plugins_test.dart`: kill a plugin host the way
 * the system would, and ask a host whether it has network. Only in a
 * debuggable build (a debug or profile APK); a release build answers
 * "not implemented", so nothing can end a host from outside the test.
 */
object PluginTestChannel {
    private const val CHANNEL = "org.dhruvanav.dhruva/plugin_test"

    fun register(engine: FlutterEngine, ctx: Context) {
        if ((ctx.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) == 0) return
        MethodChannel(engine.dartExecutor.binaryMessenger, CHANNEL).setMethodCallHandler { call, result ->
            val kind = call.argument<Int>("kind") ?: 0
            // Both can wait for the host: off the main thread.
            Thread {
                try {
                    when (call.method) {
                        "killForTest" -> result.success(PluginHostShim.killForTest(kind))
                        "probeNetworkForTest" -> result.success(PluginHostShim.probeNetworkForTest(kind))
                        else -> result.notImplemented()
                    }
                } catch (e: Throwable) {
                    result.error("plugin_test", e.message, null)
                }
            }.start()
        }
    }
}
