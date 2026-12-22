// SPDX-License-Identifier: Apache-2.0 OR MIT

package org.dhruvanav.dhruva.plugins

import android.app.Service
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.os.Message
import android.os.Messenger
import android.system.Os

/**
 * Android spike (throwaway): a second isolated service, `:jitprobe`, that the
 * app binds once before it starts the plugin host. It tries to make a tiny
 * compiled module executable and run it, and answers with the result. If the
 * system kills it for trying (SIGSYS from the Android 9 seccomp filter) or it
 * crashes, the app sees the process die and counts that as "not ok". The real
 * host is never the process that probes.
 */
class JitProbeService : Service() {
    companion object {
        const val MSG_PROBE_JIT = 1
        const val MSG_REPLY = 100
    }

    private lateinit var messenger: Messenger

    override fun onCreate() {
        super.onCreate()
        val t = HandlerThread("spike-jitprobe")
        t.start()
        messenger = Messenger(Handler(t.looper) { handle(it) })
    }

    override fun onBind(intent: Intent?): IBinder? = messenger.binder

    private fun handle(m: Message): Boolean {
        if (m.what != MSG_PROBE_JIT) return true
        val force = m.data.getInt("force", 0)
        val rc = try {
            PluginHostNative.jitProbe(force)
        } catch (e: Throwable) {
            -1
        }
        val raw = Os.getenv("SPIKE_JIT_PROBE")
        val out = try {
            org.json.JSONObject(raw ?: "{}")
        } catch (e: Exception) {
            org.json.JSONObject()
        }
        out.put("rc", rc).put("pid", Os.getpid()).put("uid", Os.getuid())
        if (!out.has("cranelift_ok")) {
            out.put("cranelift_ok", false).put("probe_error", "no result from the probe (rc $rc)")
        }
        val r = Message.obtain(null, MSG_REPLY)
        r.data = Bundle().apply { putString("json", out.toString()) }
        try {
            m.replyTo?.send(r)
        } catch (_: Exception) {
        }
        return true
    }
}
