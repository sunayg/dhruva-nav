// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva.plugins

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.Build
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
import java.io.FileDescriptor
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

/**
 * The app side of the isolated plugin host (spec 6.2). The Rust engine's
 * `AndroidLauncher` calls the `@JvmStatic` functions below through JNI, on
 * its own supervisor thread: nothing here runs on the UI thread, and nothing
 * an alarm or the chart does ever waits for it.
 *
 * Two hosts exist, one per `kind` (0 = GPL host, 1 = other-licence host),
 * each a bound isolated service in a process of its own. [launch] binds one,
 * makes a Unix socket pair, hands one end to the service and returns the
 * other as a file descriptor number. The engine speaks its protocol over it.
 *
 * Every function catches everything: this runs in the process that holds the
 * anchor alarm, and a plugin problem must never crash it.
 */
object PluginHostShim {
    // Codes of `exitReason`. Keep them equal to the table in
    // app/rust/src/android_launcher.rs.
    const val EXIT_UNKNOWN = 0
    const val EXIT_CRASHED = 1
    const val EXIT_KILLED_BY_SYSTEM = 2
    const val EXIT_STUCK = 3
    const val EXIT_KILLED_BY_US = 4

    private const val KINDS = 2
    private const val BIND_TIMEOUT_S = 30L
    private const val INIT_TIMEOUT_MS = 10_000L
    private const val PROBE_TIMEOUT_MS = 30_000L

    /** The host exits with this code when its watchdog asks to be restarted. */
    private const val HOST_STUCK_EXIT = 4

    private const val FLAGS = Context.BIND_AUTO_CREATE or Context.BIND_WAIVE_PRIORITY

    @Volatile private var app: Context? = null

    /** Service callbacks run here, never on the main thread. */
    private val callbacks = Executors.newSingleThreadExecutor { r ->
        Thread(r, "dhruva-plugin-shim").apply { isDaemon = true }
    }

    /** Replies from the host services arrive on this thread. */
    private val replyThread = HandlerThread("dhruva-plugin-reply").also { it.start() }

    private val lock = Any()

    /** The latest connection per kind, also after its process died. */
    private val current = arrayOfNulls<Conn>(KINDS)

    /** Set by [install] when the Rust glue could not start; plugins stay off. */
    @Volatile var initError: String? = null
        private set

    /** Rust: remember the Java VM and this class for the engine's launcher. */
    @JvmStatic external fun nativeInit()

    /**
     * Called once by DhruvaApplication in the app's main process. Loading the
     * bridge library here (not only from Dart) runs its JNI setup; Dart's
     * own open of the same file then gets the same library.
     */
    @JvmStatic
    fun install(ctx: Context) {
        app = ctx.applicationContext
        try {
            System.loadLibrary("dhruva_bridge")
            nativeInit()
        } catch (t: Throwable) {
            initError = "plugin glue did not start: $t"
        }
    }

    private fun serviceClass(kind: Int): Class<*>? = when (kind) {
        0 -> PluginHostService::class.java
        1 -> PluginHostService2::class.java
        else -> null
    }

    /** One bind to one host service. */
    private class Conn : ServiceConnection {
        val connected = CountDownLatch(1)
        val died = CountDownLatch(1)
        @Volatile var service: Messenger? = null
        @Volatile var pid = -1
        @Volatile var killedByUs = false
        val replies = ReplyChannel()
        private var unbound = false

        override fun onServiceConnected(name: ComponentName?, binder: IBinder?) {
            service = Messenger(binder)
            connected.countDown()
        }

        override fun onServiceDisconnected(name: ComponentName?) = gone()
        override fun onBindingDied(name: ComponentName?) = gone()
        override fun onNullBinding(name: ComponentName?) = gone()

        /**
         * The process is gone. Unbind at once: a bound service that died
         * would otherwise be started again by the system, with nothing to do.
         */
        private fun gone() {
            service = null
            died.countDown()
            connected.countDown()
            release()
        }

        @Synchronized fun release() {
            if (unbound) return
            unbound = true
            try {
                app?.unbindService(this)
            } catch (_: Throwable) {
            }
        }
    }

    /**
     * The one reply path from a host service, made once per bind. A host
     * holds the Messenger it gets as `replyTo` and could send to it as often
     * as it likes, and each Messenger we hand out costs a JNI global
     * reference in this process (the anchor-alarm process), so one Messenger
     * serves every request. A request carries a sequence number in `arg1`,
     * the host echoes it, and only the first reply with the number being
     * waited for is read; stale, unknown and repeated replies are dropped
     * without their data being touched.
     */
    private class ReplyChannel {
        private val waiting = AtomicInteger(0)
        private val slot = ArrayBlockingQueue<Bundle>(1)
        private var seq = 0
        private val asking = Any()
        private val messenger = Messenger(Handler(replyThread.looper) { m ->
            val s = m.arg1
            if (s != 0 && waiting.compareAndSet(s, 0)) slot.offer(Bundle(m.data))
            true
        })

        /**
         * Send `what` to `svc` and wait for its answer. Null if there is no
         * answer within `waitMs`, or `dead()` says the process is gone. One
         * request at a time per channel.
         */
        fun ask(svc: Messenger?, what: Int, data: Bundle, waitMs: Long, dead: () -> Boolean): Bundle? {
            if (svc == null) return null
            synchronized(asking) {
                slot.clear()
                seq = if (seq == Int.MAX_VALUE) 1 else seq + 1
                val mine = seq
                waiting.set(mine)
                val m = Message.obtain(null, what)
                m.arg1 = mine
                m.data = data
                m.replyTo = messenger
                try {
                    svc.send(m)
                } catch (_: Throwable) {
                    waiting.set(0)
                    return null
                }
                try {
                    val end = SystemClock.elapsedRealtime() + waitMs
                    while (!dead() && SystemClock.elapsedRealtime() < end) {
                        slot.poll(50, TimeUnit.MILLISECONDS)?.let { return it }
                    }
                    return slot.poll()
                } finally {
                    waiting.set(0)
                }
            }
        }
    }

    /**
     * Start (or restart) the host of `kind` and return our end of its socket
     * as a file descriptor number the caller owns, or -1.
     */
    @JvmStatic
    fun launch(kind: Int): Int = try {
        launchInner(kind)
    } catch (_: Throwable) {
        -1
    }

    private fun launchInner(kind: Int): Int {
        val ctx = app ?: return -1
        val cls = serviceClass(kind) ?: return -1
        // A fresh process for every launch: let go of the old one.
        val old = synchronized(lock) { current[kind] }
        old?.let {
            it.killedByUs = true
            it.release()
        }
        val c = Conn()
        synchronized(lock) { current[kind] = c }
        val ok = try {
            ctx.bindService(Intent(ctx, cls), FLAGS, callbacks, c)
        } catch (_: Throwable) {
            false
        }
        if (!ok || !c.connected.await(BIND_TIMEOUT_S, TimeUnit.SECONDS) || c.service == null) {
            c.killedByUs = true
            c.release()
            return -1
        }
        val a = FileDescriptor()
        val b = FileDescriptor()
        Os.socketpair(OsConstants.AF_UNIX, OsConstants.SOCK_STREAM, 0, a, b)
        val hostEnd = ParcelFileDescriptor.dup(b)
        val appEnd = ParcelFileDescriptor.dup(a)
        Os.close(a)
        Os.close(b)
        val ack = try {
            c.replies.ask(
                c.service, PluginHostService.MSG_INIT,
                Bundle().apply { putParcelable("sock", hostEnd) },
                INIT_TIMEOUT_MS,
            ) { c.died.count == 0L }
        } finally {
            hostEnd.close() // the service has its own copy
        }
        if (ack == null || !ack.getBoolean("started")) {
            appEnd.close()
            c.killedByUs = true
            c.release()
            return -1
        }
        c.pid = ack.getInt("pid", -1)
        return appEnd.detachFd()
    }

    /** End the host of `kind` now. Does not wait; safe when none runs. */
    @JvmStatic
    fun kill(kind: Int) {
        try {
            val c = synchronized(lock) { current.getOrNull(kind) } ?: return
            c.killedByUs = true
            // The service ends its own process when nobody is bound.
            callbacks.execute { c.release() }
        } catch (_: Throwable) {
        }
    }

    /**
     * Why the last host of `kind` ended, as one of the EXIT_ codes. Waits a
     * bounded time for it to be gone (its socket is already closed), and ends
     * it if it is not.
     */
    @JvmStatic
    fun exitReason(kind: Int): Int = try {
        exitReasonInner(kind)
    } catch (_: Throwable) {
        EXIT_UNKNOWN
    }

    private fun exitReasonInner(kind: Int): Int {
        val c = synchronized(lock) { current.getOrNull(kind) } ?: return EXIT_UNKNOWN
        if (c.killedByUs) return EXIT_KILLED_BY_US
        if (!c.died.await(15, TimeUnit.SECONDS)) {
            c.killedByUs = true
            c.release()
            return EXIT_KILLED_BY_US
        }
        if (c.killedByUs) return EXIT_KILLED_BY_US
        if (Build.VERSION.SDK_INT >= 30 && c.pid > 0) {
            exitInfoReason(c.pid)?.let { return it }
        }
        // Android 10 cannot say why. A host that died on its own account
        // shows up the same as one the system ended; counting it as the
        // system's keeps one odd phone from turning every plugin off.
        return EXIT_KILLED_BY_SYSTEM
    }

    private fun exitInfoReason(pid: Int): Int? {
        val ctx = app ?: return null
        val am = ctx.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager ?: return null
        repeat(5) {
            val info = am.getHistoricalProcessExitReasons(ctx.packageName, pid, 1).firstOrNull()
            if (info != null) return mapExitInfo(info.reason, info.status)
            Thread.sleep(200) // the record can lag behind the death a little
        }
        return null
    }

    /** From `ApplicationExitInfo` to our code. */
    internal fun mapExitInfo(reason: Int, status: Int): Int = when (reason) {
        ApplicationExitInfo.REASON_EXIT_SELF ->
            when (status) {
                0 -> EXIT_UNKNOWN
                HOST_STUCK_EXIT -> EXIT_STUCK
                else -> EXIT_CRASHED // the host failed (a Rust error), as on Linux
            }
        // SIGKILL is the system's (low memory killer), other signals are ours.
        ApplicationExitInfo.REASON_SIGNALED ->
            if (status == OsConstants.SIGKILL) EXIT_KILLED_BY_SYSTEM else EXIT_CRASHED
        ApplicationExitInfo.REASON_CRASH,
        ApplicationExitInfo.REASON_CRASH_NATIVE,
        ApplicationExitInfo.REASON_ANR,
        ApplicationExitInfo.REASON_INITIALIZATION_FAILURE -> EXIT_CRASHED
        else -> EXIT_KILLED_BY_SYSTEM
    }

    /**
     * Can this phone make generated code run? Binds a throwaway isolated
     * process that compiles and runs a tiny module, then lets it go. Null if
     * it works; otherwise one line why not (including "the probe process
     * died": some Android builds kill a process for trying).
     */
    @JvmStatic
    fun probeJit(): String? = try {
        probeJitInner()
    } catch (t: Throwable) {
        "the JIT probe failed: $t"
    }

    private fun probeJitInner(): String? {
        initError?.let { return it }
        val ctx = app ?: return "the app is not ready"
        val connected = CountDownLatch(1)
        val svc = AtomicReference<Messenger?>(null)
        val died = AtomicBoolean(false)
        val c = object : ServiceConnection {
            override fun onServiceConnected(name: ComponentName?, b: IBinder?) {
                svc.set(Messenger(b))
                connected.countDown()
            }
            override fun onServiceDisconnected(name: ComponentName?) {
                died.set(true)
                connected.countDown()
            }
            override fun onBindingDied(name: ComponentName?) = onServiceDisconnected(name)
        }
        val bound = ctx.bindService(Intent(ctx, JitProbeService::class.java), FLAGS, callbacks, c)
        try {
            if (!bound || !connected.await(BIND_TIMEOUT_S, TimeUnit.SECONDS) || svc.get() == null) {
                return "the probe process did not start"
            }
            val r = ReplyChannel().ask(svc.get(), JitProbeService.MSG_PROBE, Bundle(), PROBE_TIMEOUT_MS) { died.get() }
            return when {
                r != null && r.getBoolean("ok") -> null
                r != null -> "this phone cannot run generated code"
                died.get() -> "the probe process died while probing"
                else -> "no answer from the probe"
            }
        } finally {
            try {
                ctx.unbindService(c)
            } catch (_: Throwable) {
            }
        }
    }

    /** Process id of the running host of `kind`, or -1. */
    @JvmStatic
    fun pid(kind: Int): Int = try {
        val c = synchronized(lock) { current.getOrNull(kind) }
        if (c == null || c.died.count == 0L) -1 else c.pid
    } catch (_: Throwable) {
        -1
    }

    /**
     * Resident memory of the running host of `kind` in bytes, or -1 if it is
     * not known. The host reports its own (an isolated process's /proc entry
     * is hidden from the app), so this asks it; the answer is one Long and
     * a late or repeated reply is dropped (see [ReplyChannel]).
     */
    @JvmStatic
    fun memory(kind: Int): Long = try {
        val c = synchronized(lock) { current.getOrNull(kind) }
        val r = if (c == null) null else c.replies.ask(
            c.service, PluginHostService.MSG_MEMORY, Bundle(), 2_000,
        ) { c.died.count == 0L }
        r?.getLong("rss_bytes", -1L) ?: -1L
    } catch (_: Throwable) {
        -1L
    }

    // ------------------------------------------------------------ test hooks

    /**
     * Tests only: the host of `kind` ends itself with SIGKILL, as the system
     * would end it (the app is not "us" killing it). True if the message went.
     */
    @JvmStatic
    fun killForTest(kind: Int): Boolean {
        val c = synchronized(lock) { current.getOrNull(kind) } ?: return false
        val svc = c.service ?: return false
        return try {
            svc.send(Message.obtain(null, PluginHostService.MSG_SELF_KILL))
            true
        } catch (_: Throwable) {
            false
        }
    }

    /**
     * Tests only: whether the host process of `kind` can reach the network.
     * It must not. Throws if the host does not answer.
     */
    @JvmStatic
    fun probeNetworkForTest(kind: Int): Boolean {
        val c = synchronized(lock) { current.getOrNull(kind) }
            ?: throw IllegalStateException("no host of kind $kind")
        val r = c.replies.ask(c.service, PluginHostService.MSG_PROBE_NET, Bundle(), 30_000) { c.died.count == 0L }
            ?: throw IllegalStateException("the host did not answer")
        return r.getBoolean("connected")
    }
}
