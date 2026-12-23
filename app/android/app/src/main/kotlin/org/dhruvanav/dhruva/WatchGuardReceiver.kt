// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/**
 * After a reboot or an app update nothing is watching: an armed watch
 * raises the "Tap to resume" alarm at once (see [WatchGuard]). Dhruva does
 * not try to start its location service here: Android does not allow a
 * `location` foreground service to start from BOOT_COMPLETED without
 * background location.
 *
 * BOOT_COMPLETED comes after the first unlock. LOCKED_BOOT_COMPLETED is not
 * used: the guard lives in credential-encrypted storage, and a phone that
 * restarts on its own at anchor stays silent until someone unlocks it.
 */
class WatchGuardReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            Intent.ACTION_BOOT_COMPLETED,
            Intent.ACTION_MY_PACKAGE_REPLACED,
            -> WatchGuard.check(context, intent.action ?: "boot")
        }
    }
}
