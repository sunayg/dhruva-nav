// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva.plugins

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.os.Message
import android.os.Messenger
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.system.Os
import android.system.OsConstants
import org.json.JSONObject
import java.io.FileDescriptor
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/**
 * Android spike (throwaway): the app side of the isolated plugin host. Binds
 * the service, makes the socket pair, hands one end to the service and the
 * other (as an int) to the Rust client. Blocking: call it off the main thread.
 */
class PluginHostShim(private val ctx: Context) {
    private val replyThread = HandlerThread("spike-shim-reply").also { it.start() }
    private val replies = LinkedBlockingQueue<JSONObject>()
    private val replyMessenger = Messenger(Handler(replyThread.looper) { m ->
        if (m.what == PluginHostService.MSG_REPLY) {
            replies.add(JSONObject(m.data.getString("json") ?: "{}"))
        }
        true
    })

    @Volatile private var conn: Conn? = null
    @Volatile var lastDisconnectAt = 0L
        private set

    private inner class Conn : ServiceConnection {
        val connected = CountDownLatch(1)
        @Volatile var service: Messenger? = null
        @Volatile var disconnectedAt = 0L
        override fun onServiceConnected(name: ComponentName?, b: IBinder?) {
            service = Messenger(b)
            connected.countDown()
        }
        override fun onServiceDisconnected(name: ComponentName?) {
            disconnectedAt = SystemClock.elapsedRealtime()
            lastDisconnectAt = disconnectedAt
            service = null
        }
        override fun onBindingDied(name: ComponentName?) {
            onServiceDisconnected(name)
        }
    }

    private fun send(what: Int, data: Bundle = Bundle()): Boolean {
        val s = conn?.service ?: return false
        val m = Message.obtain(null, what)
        m.data = data
        m.replyTo = replyMessenger
        return try {
            s.send(m)
            true
        } catch (e: Exception) {
            false
        }
    }

    private fun ask(what: Int, data: Bundle = Bundle(), waitMs: Long = 10000): JSONObject {
        replies.clear()
        if (!send(what, data)) return JSONObject().put("error", "send failed (no service)")
        return replies.poll(waitMs, TimeUnit.MILLISECONDS)
            ?: JSONObject().put("error", "no reply in $waitMs ms")
    }

    /** Bind, make the socket pair, start the host in `mode`. */
    fun bind(mode: Int, workers: Int, pulley: Boolean): JSONObject {
        unbind()
        val t0 = SystemClock.elapsedRealtime()
        val c = Conn()
        val intent = Intent(ctx, PluginHostService::class.java)
        val ok = ctx.bindService(intent, c, Context.BIND_AUTO_CREATE or Context.BIND_WAIVE_PRIORITY)
        if (!ok) return JSONObject().put("error", "bindService returned false")
        conn = c
        if (!c.connected.await(30, TimeUnit.SECONDS)) {
            return JSONObject().put("error", "no onServiceConnected in 30 s")
        }
        val connectedMs = SystemClock.elapsedRealtime() - t0
        val a = FileDescriptor()
        val b = FileDescriptor()
        Os.socketpair(OsConstants.AF_UNIX, OsConstants.SOCK_STREAM, 0, a, b)
        val hostEnd = ParcelFileDescriptor.dup(b)
        val appEnd = ParcelFileDescriptor.dup(a)
        Os.close(a)
        Os.close(b)
        val data = Bundle().apply {
            putParcelable("sock", hostEnd)
            putInt("mode", mode)
            putInt("workers", workers)
            putInt("pulley", if (pulley) 1 else 0)
        }
        val r = ask(PluginHostService.MSG_INIT, data)
        hostEnd.close() // the service has its own copy
        r.put("fd", appEnd.detachFd())
        r.put("connected_ms", connectedMs)
        r.put("bind_total_ms", SystemClock.elapsedRealtime() - t0)
        return r
    }

    fun unbind() {
        val c = conn ?: return
        conn = null
        try {
            ctx.unbindService(c)
        } catch (_: Exception) {
        }
    }

    fun probe(marker: String, dbdir: String, lport: Int): JSONObject =
        ask(PluginHostService.MSG_PROBE, Bundle().apply {
            putString("marker", marker)
            putString("dbdir", dbdir)
            putInt("lport", lport)
        }, 30000)

    /** Kernel and engine kind (Cranelift or Pulley) as the host process sees them. */
    fun hostInfo(): JSONObject = ask(PluginHostService.MSG_INFO)

    fun memory(): JSONObject = ask(PluginHostService.MSG_MEMORY)

    /** The service kills itself; waits for the disconnect callback. */
    fun selfKill(): JSONObject {
        val c = conn ?: return JSONObject().put("error", "not bound")
        val t0 = SystemClock.elapsedRealtime()
        send(PluginHostService.MSG_SELF_KILL)
        while (c.disconnectedAt == 0L && SystemClock.elapsedRealtime() - t0 < 15000) Thread.sleep(5)
        return JSONObject()
            .put("died", c.disconnectedAt != 0L)
            .put("death_seen_ms", if (c.disconnectedAt == 0L) -1 else c.disconnectedAt - t0)
    }

    fun selfStop(): JSONObject {
        send(PluginHostService.MSG_SELF_STOP)
        return JSONObject().put("sent", true)
    }

    /** A deliberate abort() in the host; waits for the disconnect. */
    fun abort(): JSONObject {
        val c = conn ?: return JSONObject().put("error", "not bound")
        val t0 = SystemClock.elapsedRealtime()
        send(PluginHostService.MSG_ABORT)
        while (c.disconnectedAt == 0L && SystemClock.elapsedRealtime() - t0 < 15000) Thread.sleep(5)
        return JSONObject()
            .put("died", c.disconnectedAt != 0L)
            .put("death_seen_ms", if (c.disconnectedAt == 0L) -1 else c.disconnectedAt - t0)
    }

    /** Check 8: hand the service a folder to write to (through binder). */
    fun dirTest(dirPath: String): JSONObject {
        val fd = Os.open(dirPath, OsConstants.O_RDONLY, 0)
        val pfd = ParcelFileDescriptor.dup(fd)
        Os.close(fd)
        val r = ask(PluginHostService.MSG_DIR, Bundle().apply { putParcelable("dir", pfd) })
        pfd.close()
        return r
    }

    /** Open `dirPath` and give the int to the Rust client (it is closed by `closeFd`). */
    fun openDirFd(dirPath: String): Int {
        val fd = Os.open(dirPath, OsConstants.O_RDONLY, 0)
        val pfd = ParcelFileDescriptor.dup(fd)
        Os.close(fd)
        return pfd.detachFd()
    }

    /** Check 5, condition 1: `n` kills in a row, each followed by a re-bind. */
    fun killCycles(n: Int, mode: Int, workers: Int, paceMs: Long): JSONObject {
        val cycles = org.json.JSONArray()
        for (i in 0 until n) {
            val t0 = SystemClock.elapsedRealtime()
            val k = selfKill()
            val b = bind(mode, workers, false)
            val fd = b.optInt("fd", -1)
            if (fd >= 0) {
                // The Rust side is not told: this stress only churns the process.
                try { ParcelFileDescriptor.adoptFd(fd).close() } catch (_: Exception) {}
            }
            cycles.put(JSONObject()
                .put("i", i)
                .put("death_seen_ms", k.optLong("death_seen_ms"))
                .put("pid", b.optInt("pid", -1))
                .put("cycle_ms", SystemClock.elapsedRealtime() - t0))
            val left = paceMs - (SystemClock.elapsedRealtime() - t0)
            if (left > 0) Thread.sleep(left)
        }
        return JSONObject().put("cycles", cycles)
    }

    /** Send a signal from the app uid. Throws away nothing: the errno is the answer. */
    fun externalSignal(pid: Int, sig: Int): JSONObject = try {
        Os.kill(pid, sig)
        JSONObject().put("sent", true)
    } catch (e: android.system.ErrnoException) {
        JSONObject().put("sent", false).put("errno", e.errno).put("text", e.message)
    }
}
