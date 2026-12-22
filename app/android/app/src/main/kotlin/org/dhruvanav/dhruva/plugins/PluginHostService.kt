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
import android.content.pm.PackageManager
import android.location.LocationManager
import org.json.JSONObject
import java.io.File

/**
 * Android spike (throwaway): the plugin host as an isolated service
 * (`android:isolatedProcess`, process `:pluginhost`). It runs in a process
 * with its own uid, no permissions and no network. The app talks to it
 * through a Messenger; the socket pair end arrives as a ParcelFileDescriptor.
 */
class PluginHostService : Service() {
    companion object {
        const val MSG_INIT = 1
        const val MSG_PROBE = 2
        const val MSG_SELF_KILL = 3
        const val MSG_SELF_STOP = 4
        const val MSG_ABORT = 5
        const val MSG_MEMORY = 6
        const val MSG_DIR = 7
        const val MSG_INFO = 8
        const val MSG_REPLY = 100
    }

    private lateinit var thread: HandlerThread
    private lateinit var messenger: Messenger

    override fun onCreate() {
        super.onCreate()
        thread = HandlerThread("spike-host-msg")
        thread.start()
        messenger = Messenger(Handler(thread.looper) { handle(it) })
    }

    override fun onBind(intent: Intent?): IBinder? = messenger.binder

    private fun reply(m: Message, json: JSONObject) {
        val to = m.replyTo ?: return
        val r = Message.obtain(null, MSG_REPLY)
        r.data = Bundle().apply { putString("json", json.toString()) }
        try {
            to.send(r)
        } catch (_: Exception) {
        }
    }

    @Suppress("DEPRECATION")
    private fun handle(m: Message): Boolean {
        val data = m.data
        data.classLoader = ParcelFileDescriptor::class.java.classLoader
        when (m.what) {
            MSG_INIT -> {
                val pfd = data.getParcelable<ParcelFileDescriptor>("sock")
                val fd = pfd?.detachFd() ?: -1
                val mode = data.getInt("mode")
                val workers = data.getInt("workers", 2)
                val pulley = data.getInt("pulley", 0)
                val out = JSONObject().put("pid", Os.getpid()).put("uid", Os.getuid())
                if (fd < 0) {
                    out.put("error", "no socket")
                } else {
                    // The host blocks for the whole session: own thread.
                    Thread({
                        val code = try {
                            PluginHostNative.runHost(fd, mode, workers, pulley)
                        } catch (e: Throwable) {
                            -1
                        }
                        android.util.Log.i("SPIKE", "runHost ended: $code")
                    }, "spike-host").start()
                    out.put("started", true)
                }
                reply(m, out)
            }
            MSG_PROBE -> reply(m, probe(data.getString("marker") ?: "", data.getString("dbdir") ?: "", data.getInt("lport")))
            MSG_INFO -> {
                val out = JSONObject().put("kernel", Os.uname().release).put("pid", Os.getpid())
                val e = Os.getenv("SPIKE_ENGINE")
                try {
                    if (e != null) {
                        val j = JSONObject(e)
                        out.put("engine", j.getString("engine"))
                        out.put("cranelift_ok", j.getBoolean("cranelift_ok"))
                        out.put("probe_error", j.getString("probe_error"))
                    } else {
                        out.put("engine", "unknown (host not started yet)")
                    }
                } catch (ex: Exception) {
                    out.put("engine_raw", e ?: "")
                }
                reply(m, out)
            }
            MSG_SELF_KILL -> Os.kill(Os.getpid(), OsConstants.SIGKILL)
            MSG_SELF_STOP -> Os.kill(Os.getpid(), OsConstants.SIGSTOP)
            MSG_ABORT -> PluginHostNative.abortSelf()
            MSG_MEMORY -> reply(m, memory())
            MSG_DIR -> {
                val pfd = data.getParcelable<ParcelFileDescriptor>("dir")
                val out = JSONObject()
                if (pfd == null) {
                    out.put("error", "no dir")
                } else {
                    val fd = pfd.fd
                    out.put("openat_errno", PluginHostNative.dirAccess(fd, 0))
                    out.put("procfd_errno", PluginHostNative.dirAccess(fd, 1))
                    pfd.close()
                }
                reply(m, out)
            }
        }
        return true
    }

    /** Check 6: what this process can reach. Same code runs in the app as a control. */
    private fun probe(marker: String, dbdir: String, lport: Int): JSONObject = Probe.run(this, marker, dbdir, lport)

    private fun memory(): JSONObject {
        val out = JSONObject()
        try {
            val status = File("/proc/self/status").readLines()
            out.put("vmrss_kb", status.firstOrNull { it.startsWith("VmRSS:") } ?: "")
            out.put("vmhwm_kb", status.firstOrNull { it.startsWith("VmHWM:") } ?: "")
        } catch (e: Exception) {
            out.put("proc_error", e.toString())
        }
        val mi = android.os.Debug.MemoryInfo()
        android.os.Debug.getMemoryInfo(mi)
        out.put("debug_total_pss_kb", mi.totalPss)
        return out
    }
}

/** What an app or an isolated process can open (spike check 6). */
object Probe {
    fun run(ctx: android.content.Context, marker: String, dbdir: String, lport: Int): JSONObject {
        val out = JSONObject()
        out.put("pid", Os.getpid()).put("uid", Os.getuid())
        out.put("marker_open", tryOp { val fd = Os.open(marker, OsConstants.O_RDONLY, 0); Os.close(fd) })
        out.put("dbdir_list", tryOp { File(dbdir).list() ?: throw java.io.IOException("list null") })
        out.put("dbdir_open", tryOp { val fd = Os.open(dbdir, OsConstants.O_RDONLY, 0); Os.close(fd) })
        out.put("inet_socket", tryOp {
            val fd = Os.socket(OsConstants.AF_INET, OsConstants.SOCK_STREAM, 0)
            Os.close(fd)
        })
        out.put("inet6_socket", tryOp {
            val fd = Os.socket(OsConstants.AF_INET6, OsConstants.SOCK_STREAM, 0)
            Os.close(fd)
        })
        // Network: a socket() may succeed (Android 12+ enforces INTERNET when
        // traffic is sent); what counts is whether connect() gets through.
        out.put("tcp_localhost", connect("127.0.0.1", lport))
        out.put("tcp_8_8_8_8_53", connect("8.8.8.8", 53))
        out.put("tcp_1_1_1_1_443", connect("1.1.1.1", 443))
        out.put("fine_location_permission", ctx.checkSelfPermission(
            android.Manifest.permission.ACCESS_FINE_LOCATION) == PackageManager.PERMISSION_GRANTED)
        out.put("location_last_known", tryOp {
            val lm = ctx.getSystemService(android.content.Context.LOCATION_SERVICE) as LocationManager
            lm.getLastKnownLocation(LocationManager.GPS_PROVIDER)
        })
        return out
    }

    /** "connected" or why not, with the time it took. */
    private fun connect(host: String, port: Int): String {
        val t0 = System.nanoTime()
        return try {
            val s = java.net.Socket()
            s.connect(java.net.InetSocketAddress(host, port), 3000)
            s.close()
            "connected in ${(System.nanoTime() - t0) / 1000000} ms"
        } catch (e: Throwable) {
            "failed after ${(System.nanoTime() - t0) / 1000000} ms: ${e.javaClass.simpleName}: ${e.message}"
        }
    }

    /** "ok" or the exception, so the report shows why. */
    private fun tryOp(f: () -> Any?): String = try {
        f()
        "ok"
    } catch (e: Throwable) {
        "denied: ${e.javaClass.simpleName}: ${e.message}"
    }
}
