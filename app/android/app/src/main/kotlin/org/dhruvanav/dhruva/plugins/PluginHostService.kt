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
import android.os.ParcelFileDescriptor
import android.system.Os
import android.system.OsConstants
import java.net.InetSocketAddress
import java.net.Socket
import kotlin.system.exitProcess

/**
 * The plugin host as an isolated service (`android:isolatedProcess`, process
 * `:pluginhost`): its own uid, no permissions, no network. It runs in a
 * process with no app code and no Flutter (see DhruvaApplication).
 *
 * The app talks to it through a [Messenger]. The one real channel, a Unix
 * socket pair, comes as a ParcelFileDescriptor in the first message; the
 * host library (`libdhruva_plugin_host.so`, Rust) serves the engine on it.
 *
 * Only this file and the probe service below run in the host processes, so
 * only this file is `Apache-2.0 OR MIT`.
 */
open class PluginHostService : Service() {
    companion object {
        /** App to host: start serving on the socket in `sock`. */
        const val MSG_INIT = 1

        /** App to host (tests only): try to reach the network. */
        const val MSG_PROBE_NET = 2

        /** App to host (tests only): end this process with SIGKILL, like the system would. */
        const val MSG_SELF_KILL = 3

        /** App to host: report this process's resident memory. */
        const val MSG_MEMORY = 4

        /** Host to app: the answer to the message that carried `replyTo`. */
        const val MSG_REPLY = 100

        init {
            System.loadLibrary("dhruva_plugin_host")
        }

        /** Rust: serve the engine on `fd` (takes it) until it is done. Returns the exit code. */
        @JvmStatic
        external fun runHost(fd: Int): Int
    }

    private lateinit var thread: HandlerThread
    private lateinit var messenger: Messenger

    override fun onCreate() {
        super.onCreate()
        thread = HandlerThread("dhruva-host-msg")
        thread.start()
        messenger = Messenger(Handler(thread.looper) { handle(it) })
    }

    override fun onBind(intent: Intent?): IBinder? = messenger.binder

    /**
     * Nobody is bound any more (the app asked for the host to end, or the
     * app is gone): this process has no other use, so it ends at once. A
     * host with a stuck plugin thread never ends by itself.
     */
    override fun onDestroy() {
        super.onDestroy()
        android.os.Process.killProcess(android.os.Process.myPid())
    }

    private fun reply(m: Message, data: Bundle) {
        val to = m.replyTo ?: return
        val r = Message.obtain(null, MSG_REPLY)
        r.data = data
        // The app matches the answer to its request by this number.
        r.arg1 = m.arg1
        try {
            to.send(r)
        } catch (_: Exception) {
        }
    }

    @Suppress("DEPRECATION")
    private fun handle(m: Message): Boolean {
        try {
            when (m.what) {
                MSG_INIT -> {
                    m.data.classLoader = ParcelFileDescriptor::class.java.classLoader
                    val pfd = m.data.getParcelable<ParcelFileDescriptor>("sock")
                    val fd = pfd?.detachFd() ?: -1
                    val out = Bundle().apply { putInt("pid", Os.getpid()) }
                    if (fd < 0) {
                        out.putBoolean("started", false)
                    } else {
                        // The host blocks for the whole session: a thread of its own.
                        Thread({
                            val code = try {
                                runHost(fd)
                            } catch (_: Throwable) {
                                1
                            }
                            // The session is over (or the host asked to be
                            // restarted: 4). A fresh process serves the next one.
                            exitProcess(code)
                        }, "dhruva-host").start()
                        out.putBoolean("started", true)
                    }
                    reply(m, out)
                }
                MSG_PROBE_NET -> reply(m, Bundle().apply { putBoolean("connected", reachesNetwork()) })
                MSG_MEMORY -> reply(m, Bundle().apply { putLong("rss_bytes", residentBytes()) })
                MSG_SELF_KILL -> Os.kill(Os.getpid(), OsConstants.SIGKILL)
            }
        } catch (_: Throwable) {
            // A message must never take the host service down by itself.
        }
        return true
    }

    /** Resident set of this process in bytes (statm: pages), or -1. */
    private fun residentBytes(): Long = try {
        val pages = java.io.File("/proc/self/statm").readText().trim().split(' ')[1].toLong()
        pages * Os.sysconf(OsConstants._SC_PAGESIZE)
    } catch (_: Throwable) {
        -1L
    }

    /** True if this process can open a TCP connection to anywhere (it must not). */
    private fun reachesNetwork(): Boolean {
        for ((host, port) in listOf("8.8.8.8" to 53, "1.1.1.1" to 443)) {
            try {
                Socket().use { it.connect(InetSocketAddress(host, port), 1500) }
                return true
            } catch (_: Throwable) {
            }
        }
        return false
    }
}

/** The second host process, for plugins under other licences (HostKind::Other). */
class PluginHostService2 : PluginHostService()

/**
 * A throwaway isolated process (`:jitprobe`) that the app binds once per run
 * before it starts a host. It compiles and runs a tiny module. On a phone
 * that cannot make code executable the system may kill the process for
 * trying (SIGSYS); the app sees it die and plugins stay off for the run.
 * The real host is never the process that probes.
 */
class JitProbeService : Service() {
    companion object {
        /** App to probe: run the probe. */
        const val MSG_PROBE = 1

        /** Probe to app: `ok` is true if the JIT works. */
        const val MSG_REPLY = 100

        init {
            System.loadLibrary("dhruva_plugin_host")
        }

        /** Rust: compile and run a tiny module. 0 is ok. */
        @JvmStatic
        external fun probeJit(): Int
    }

    private lateinit var messenger: Messenger

    override fun onCreate() {
        super.onCreate()
        val t = HandlerThread("dhruva-jit-probe")
        t.start()
        messenger = Messenger(Handler(t.looper) { m ->
            if (m.what == MSG_PROBE) {
                val ok = try {
                    probeJit() == 0
                } catch (_: Throwable) {
                    false
                }
                val r = Message.obtain(null, MSG_REPLY)
                r.arg1 = m.arg1
                r.data = Bundle().apply { putBoolean("ok", ok) }
                try {
                    m.replyTo?.send(r)
                } catch (_: Exception) {
                }
            }
            true
        })
    }

    override fun onBind(intent: Intent?): IBinder? = messenger.binder

    override fun onDestroy() {
        super.onDestroy()
        android.os.Process.killProcess(android.os.Process.myPid())
    }
}
