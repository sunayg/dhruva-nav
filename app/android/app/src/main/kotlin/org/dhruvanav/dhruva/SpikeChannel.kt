// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.system.Os
import android.system.OsConstants
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodChannel
import org.dhruvanav.dhruva.plugins.PluginHostShim
import org.dhruvanav.dhruva.plugins.Probe
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.concurrent.Executors

/**
 * Android spike (throwaway): lets the Dart integration test
 * (integration_test/plugin_spike_test.dart) drive the isolated plugin host
 * service. Every method takes and returns a JSON string and runs off the main
 * thread.
 */
class SpikeChannel(private val ctx: Context, messenger: BinaryMessenger) {
    private val shim = PluginHostShim(ctx)
    private val pool = Executors.newCachedThreadPool()
    private val main = Handler(Looper.getMainLooper())
    @Volatile private var hostPid = -1

    init {
        MethodChannel(messenger, "org.dhruvanav.dhruva/spike").setMethodCallHandler { call, result ->
            val args = JSONObject(call.arguments as? String ?: "{}")
            pool.execute {
                val out = try {
                    handle(call.method, args)
                } catch (e: Throwable) {
                    JSONObject().put("error", e.toString())
                }
                main.post { result.success(out.toString()) }
            }
        }
    }

    /** A TCP listener on 127.0.0.1 for check 6: counts who gets through. */
    private val listener: java.net.ServerSocket by lazy {
        val ss = java.net.ServerSocket(0, 50, java.net.InetAddress.getByName("127.0.0.1"))
        Thread({
            while (true) {
                try {
                    ss.accept().close()
                    accepts.incrementAndGet()
                } catch (e: Exception) {
                    break
                }
            }
        }, "spike-listener").also { it.isDaemon = true }.start()
        ss
    }
    private val accepts = java.util.concurrent.atomic.AtomicInteger(0)

    private fun probe(): JSONObject {
        val port = listener.localPort
        val dbdir = ctx.applicationInfo.dataDir + "/databases"
        val a0 = accepts.get()
        val iso = shim.probe(marker.path, dbdir, port)
        Thread.sleep(300) // a late accept would show up
        val a1 = accepts.get()
        val ctl = Probe.run(ctx, marker.path, dbdir, port)
        Thread.sleep(300)
        val a2 = accepts.get()
        return JSONObject()
            .put("isolated", iso)
            .put("control_app", ctl)
            .put("listener_port", port)
            .put("listener_accepts_from_isolated_probe", a1 - a0)
            .put("listener_accepts_from_app_control", a2 - a1)
    }

    private fun deviceInfo(): JSONObject {
        val fp = Build.FINGERPRINT ?: ""
        val emulator = fp.startsWith("generic") || fp.contains("emulator") ||
            Build.HARDWARE == "ranchu" || Build.HARDWARE == "goldfish" ||
            (Build.PRODUCT ?: "").contains("sdk") || (Build.MODEL ?: "").contains("Android SDK")
        return JSONObject()
            .put("sdk", Build.VERSION.SDK_INT)
            .put("release", Build.VERSION.RELEASE)
            .put("model", Build.MODEL)
            .put("manufacturer", Build.MANUFACTURER)
            .put("device", Build.DEVICE)
            .put("hardware", Build.HARDWARE)
            .put("fingerprint", fp)
            .put("kernel_app", Os.uname().release)
            .put("physical_device", !emulator)
            .put("page_size", Os.sysconf(OsConstants._SC_PAGESIZE))
    }

    private val spikeDir get() = File(ctx.filesDir, "spike")
    private val dataDir get() = File(ctx.filesDir, "spike-data")
    private val marker get() = File(ctx.filesDir, "spike-marker.txt")

    private fun handle(method: String, a: JSONObject): JSONObject = when (method) {
        "info" -> info()
        "prepare" -> prepare()
        "bind" -> {
            val r = shim.bind(a.optInt("mode"), a.optInt("workers", 2))
            hostPid = r.optInt("pid", -1)
            r
        }
        "probeJit" -> shim.probeJit(a.optBoolean("force"))
        "unbind" -> { shim.unbind(); JSONObject() }
        "killCycles" -> shim.killCycles(a.optInt("n", 10), a.optInt("mode"), a.optInt("workers", 2), a.optLong("pace_ms", 0))
        "selfKill" -> shim.selfKill()
        "selfStop" -> shim.selfStop()
        "abort" -> shim.abort()
        "signal" -> shim.externalSignal(hostPid, a.optInt("sig"))
        "probe" -> probe()
        "hostInfo" -> shim.hostInfo()
        "deviceInfo" -> deviceInfo()
        "memory" -> memory()
        "exitReasons" -> exitReasons()
        "binderDirTest" -> shim.dirTest(dataDir.path)
        "setDirMode" -> {
            dataDir.mkdirs()
            dataDir.listFiles()?.forEach { it.delete() }
            Os.chmod(dataDir.path, a.optInt("mode", 448)) // 448 = 0700
            JSONObject().put("mode", a.optInt("mode", 448))
        }
        "openDirFd" -> JSONObject().put("fd", shim.openDirFd(dataDir.path))
        "closeFd" -> {
            try { ParcelFileDescriptor.adoptFd(a.optInt("fd")).close() } catch (_: Exception) {}
            JSONObject()
        }
        "listDir" -> {
            val l = JSONArray()
            dataDir.listFiles()?.forEach {
                l.put(JSONObject().put("name", it.name).put("bytes", it.length()))
            }
            JSONObject().put("files", l)
        }
        "apkInfo" -> apkInfo()
        else -> JSONObject().put("error", "unknown method $method")
    }

    private fun info(): JSONObject = JSONObject()
        .put("sdk", Build.VERSION.SDK_INT)
        .put("abis", JSONArray(Build.SUPPORTED_ABIS.toList()))
        .put("model", Build.MODEL)
        .put("page_size", Os.sysconf(OsConstants._SC_PAGESIZE))
        .put("cores", Runtime.getRuntime().availableProcessors())
        .put("pkg", ctx.packageName)
        .put("native_lib_dir", ctx.applicationInfo.nativeLibraryDir)
        .put("process", SpikeApplication.processName(ctx.applicationContext as android.app.Application))

    /** Copy the .wasm assets to files/spike, make the marker file and the data folder. */
    private fun prepare(): JSONObject {
        spikeDir.mkdirs()
        val names = ctx.assets.list("spike") ?: emptyArray()
        for (n in names) {
            ctx.assets.open("spike/$n").use { i -> File(spikeDir, n).outputStream().use { o -> i.copyTo(o) } }
        }
        marker.writeText("app private file")
        dataDir.mkdirs()
        File(ctx.applicationInfo.dataDir, "databases").mkdirs() // so a refused list is a refusal, not a missing folder
        return JSONObject()
            .put("dir", spikeDir.path)
            .put("data_dir", dataDir.path)
            .put("marker", marker.path)
            .put("files", JSONArray(names.toList()))
    }

    /** Check 9: which ways of reading the host's memory work from the app. */
    private fun memory(): JSONObject {
        val out = JSONObject()
        out.put("host_self_report", shim.memory())
        val pid = hostPid
        out.put("pid", pid)
        out.put("proc_status_from_app", try {
            File("/proc/$pid/status").readLines().firstOrNull { it.startsWith("VmRSS:") } ?: "no VmRSS line"
        } catch (e: Throwable) {
            "denied: $e"
        })
        val am = ctx.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        out.put("am_process_memory_info", try {
            val t0 = System.nanoTime()
            val mi = am.getProcessMemoryInfo(intArrayOf(pid))
            JSONObject()
                .put("pss_kb", if (mi.isNotEmpty()) mi[0].totalPss else -1)
                .put("call_ms", (System.nanoTime() - t0) / 1e6)
        } catch (e: Throwable) {
            "denied: $e"
        })
        return out
    }

    /** Check 10: why did host processes end (API 30+). */
    private fun exitReasons(): JSONObject {
        val out = JSONObject().put("sdk", Build.VERSION.SDK_INT)
        if (Build.VERSION.SDK_INT < 30) {
            return out.put("available", false)
                .put("note", "getHistoricalProcessExitReasons needs API 30; only binder death is visible")
        }
        val am = ctx.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        val l = JSONArray()
        for (e in am.getHistoricalProcessExitReasons(ctx.packageName, 0, 30)) {
            l.put(JSONObject()
                .put("process", e.processName)
                .put("pid", e.pid)
                .put("reason", e.reason)
                .put("reason_name", reasonName(e.reason))
                .put("status", e.status)
                .put("description", e.description ?: "")
                .put("timestamp", e.timestamp))
        }
        return out.put("available", true).put("reasons", l)
    }

    private fun reasonName(r: Int): String = when (r) {
        ApplicationExitInfo.REASON_CRASH -> "CRASH"
        ApplicationExitInfo.REASON_CRASH_NATIVE -> "CRASH_NATIVE"
        ApplicationExitInfo.REASON_LOW_MEMORY -> "LOW_MEMORY"
        ApplicationExitInfo.REASON_SIGNALED -> "SIGNALED"
        ApplicationExitInfo.REASON_USER_REQUESTED -> "USER_REQUESTED"
        ApplicationExitInfo.REASON_OTHER -> "OTHER"
        ApplicationExitInfo.REASON_EXIT_SELF -> "EXIT_SELF"
        ApplicationExitInfo.REASON_DEPENDENCY_DIED -> "DEPENDENCY_DIED"
        else -> "reason_$r"
    }

    /** Item 12: sizes. */
    private fun apkInfo(): JSONObject {
        val out = JSONObject()
        out.put("apk_bytes", File(ctx.applicationInfo.sourceDir).length())
        val libs = JSONObject()
        File(ctx.applicationInfo.nativeLibraryDir).listFiles()?.forEach { libs.put(it.name, it.length()) }
        out.put("extracted_native_libs", libs)
        out.put("extract_native_libs",
            (ctx.applicationInfo.flags and android.content.pm.ApplicationInfo.FLAG_EXTRACT_NATIVE_LIBS) != 0)
        return out
    }
}
