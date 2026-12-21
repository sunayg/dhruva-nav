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
            view.data?.scheme == "content" &&
            (view.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) == 0
        if (fresh) {
            // A fresh intent: only what names the file is copied. The
            // sender's own flags (MULTIPLE_TASK, NEW_DOCUMENT, CLEAR_TASK)
            // must not decide how the app's task is started.
            val token = java.util.UUID.randomUUID().toString()
            MainActivity.handOverToken = token
            val forward = Intent(this, MainActivity::class.java).apply {
                putExtra(MainActivity.EXTRA_HAND_OVER, token)
                action = view.action
                setDataAndType(view.data, view.type)
                clipData = view.clipData
                flags = Intent.FLAG_ACTIVITY_NEW_TASK or
                    Intent.FLAG_ACTIVITY_CLEAR_TOP or
                    Intent.FLAG_ACTIVITY_SINGLE_TOP or
                    Intent.FLAG_GRANT_READ_URI_PERMISSION
            }
            startActivity(forward)
        }
        finish()
    }
}
