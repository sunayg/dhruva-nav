// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.app.Activity
import android.content.Intent
import android.os.Bundle

/**
 * Receives "Open with Dhruva" (VIEW of a GPX file) and hands it to
 * MainActivity. It has no screen: it forwards the intent and finishes at
 * once, so another app's intent never decides how the app's own task is
 * started. MainActivity keeps only the launcher filter and is singleTop.
 */
class OpenFileActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val view = intent
        // Not a fresh open (recreated, or restored from the recents list):
        // the file was handled the first time.
        val fresh = savedInstanceState == null &&
            view != null &&
            view.action == Intent.ACTION_VIEW &&
            view.data != null &&
            (view.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) == 0
        if (fresh) {
            val forward = Intent(view).apply {
                setClass(this@OpenFileActivity, MainActivity::class.java)
                addFlags(
                    Intent.FLAG_ACTIVITY_NEW_TASK or
                        Intent.FLAG_ACTIVITY_CLEAR_TOP or
                        Intent.FLAG_ACTIVITY_SINGLE_TOP or
                        Intent.FLAG_GRANT_READ_URI_PERMISSION,
                )
            }
            startActivity(forward)
        }
        finish()
    }
}
