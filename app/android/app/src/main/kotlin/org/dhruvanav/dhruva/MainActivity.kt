// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.content.Context
import android.content.Intent
import android.media.AudioManager
import android.os.Build
import android.net.Uri
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import android.view.WindowManager
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.EventChannel
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.util.concurrent.CountDownLatch

class MainActivity : FlutterActivity() {
    companion object {
        /** Alarm stream volume before the anchor alarm raised it. */
        private var savedAlarmVolume: Int? = null

        /**
         * True only while the anchor alarm screen is up. Kept here so an
         * activity created by the alarm's full-screen intent applies it too.
         */
        private var overLockScreen = false

        /** Waits for a copy to open, at most this long. */
        private const val OPEN_TIMEOUT_S = 30L

        /**
         * Set in this process by [OpenFileActivity] just before it hands a
         * file over, and used up by the first VIEW that carries it. Another
         * app cannot know it, so a VIEW sent straight to this exported
         * activity is ignored.
         */
        @Volatile var handOverToken: String? = null
        const val EXTRA_HAND_OVER = "org.dhruvanav.dhruva.HAND_OVER"

        /**
         * True while the app is on screen. The import service shows its end
         * notification only when it is not. (The import service itself
         * outlives this activity: onDestroy does not stop it.)
         */
        @Volatile var resumed = false
    }

    /**
     * A GPX file another app opened with Dhruva, until Dart takes it. The
     * content is opened (and its name and size read) the moment the intent
     * arrives: the sender's read grant belongs to the intent and can lapse
     * before Dart asks. An open descriptor outlives a revoked grant.
     */
    private class Pending(val uri: Uri) {
        @Volatile var pfd: ParcelFileDescriptor? = null
        @Volatile var name: String? = null
        @Volatile var size: Long = -1L
        @Volatile var error: Exception? = null
        @Volatile var closed = false
        val opened = CountDownLatch(1)

        /** Close the descriptor (also if it is still being opened). */
        @Synchronized fun close() {
            closed = true
            try { pfd?.close() } catch (_: Exception) {}
            pfd = null
        }
    }

    private val pendingLock = Any()
    private var pending: Pending? = null
    private var openFileChannel: MethodChannel? = null
    private var chartImport: ChartImport? = null
    private var networkInfo: NetworkInfo? = null
    private var gpsSource: GpsSource? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        // The app's engine runs from here: the watch guard stays quiet.
        WatchGuard.appOpened = true
        super.onCreate(savedInstanceState)
        applyLockScreen()
        // A recreated activity (savedInstanceState) or one restored from
        // the recents list has an old VIEW intent: that file was handled.
        val stale = savedInstanceState != null ||
            (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0
        if (!stale) viewedUri(intent)?.let { accept(it) }
    }

    override fun onResume() {
        super.onResume()
        resumed = true
    }

    override fun onPause() {
        resumed = false
        super.onPause()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        viewedUri(intent)?.let {
            accept(it)
            openFileChannel?.invokeMethod("opened", null)
        }
    }

    /**
     * Start opening [uri] now, on a background thread (a content provider
     * can block). A newer file replaces an older one, which is closed.
     */
    private fun accept(uri: Uri) {
        val p = Pending(uri)
        synchronized(pendingLock) {
            pending?.close()
            pending = p
        }
        Thread {
            try {
                contentResolver.query(
                    uri,
                    arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE),
                    null, null, null,
                )?.use {
                    if (it.moveToFirst()) {
                        p.name = it.getString(0)
                        if (!it.isNull(1)) p.size = it.getLong(1)
                    }
                }
                val fd = contentResolver.openFileDescriptor(uri, "r")
                    ?: throw IllegalStateException("no stream")
                synchronized(p) {
                    if (p.closed) fd.close() else p.pfd = fd
                }
            } catch (e: Exception) {
                p.error = e
            } finally {
                p.opened.countDown()
            }
        }.start()
    }

    /** Hand the waiting file to a copy; nothing is waiting afterwards. */
    private fun takePending(): Pending? = synchronized(pendingLock) {
        val p = pending
        pending = null
        p
    }

    /**
     * The file of a VIEW that [OpenFileActivity] handed over: a `content`
     * URI only (never `file`), with the one-time hand-over token.
     */
    private fun viewedUri(intent: Intent?): Uri? {
        if (intent?.action != Intent.ACTION_VIEW) return null
        val token = intent.getStringExtra(EXTRA_HAND_OVER)
        val expected = handOverToken
        if (token == null || token != expected) return null
        handOverToken = null
        val uri = intent.data ?: return null
        return if (uri.scheme == "content") uri else null
    }

    @Suppress("DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (chartImport?.onActivityResult(requestCode, resultCode, data) == true) return
        super.onActivityResult(requestCode, resultCode, data)
    }

    override fun onDestroy() {
        // The engine goes with this activity: a download cannot go on, so
        // its service must not stay up with a notification that lies.
        ChartDownloadService.listener = null
        networkInfo?.stop()
        networkInfo = null
        gpsSource?.onCancel(null)
        gpsSource = null
        if (isFinishing) ChartDownloadService.stop(this)
        chartImport?.dispose()
        // A file nobody took: let go of its descriptor.
        takePending()?.close()
        super.onDestroy()
    }

    /** A copy is refused above this (1 GiB), in Dart too. */
    private val copyLimit = 1L shl 30

    /** A reported or real size over [copyLimit]. */
    private class TooBig(name: String) : Exception("larger than 1 GiB")

    /** [name] as a plain file name; "import.gpx" if nothing usable. */
    private fun safeName(name: String?): String {
        val base = (name ?: "").substringAfterLast('/').substringAfterLast('\\')
            .filter { it.code >= 0x20 && it.code != 0x7f }.trim()
        val bad = base.isEmpty() || base == "." || base == ".." ||
            (name ?: "").contains('\u0000') ||
            base.toByteArray(Charsets.UTF_8).size > 255
        return if (bad) "import.gpx" else base
    }

    /**
     * Copy the opened file into cache/gpx-import/<id>/<name> (the engine
     * reads paths, not content URIs; Dart's cache folder is the same one,
     * and a folder of its own means two files never share a path). Reads
     * from the descriptor opened when the intent arrived, and closes it
     * when done. Stops at 1 GiB and deletes the partial copy on any
     * failure. Throws a [CopyFailed] that carries the file name.
     */
    private fun copyToCache(p: Pending): String {
        if (!p.opened.await(OPEN_TIMEOUT_S, java.util.concurrent.TimeUnit.SECONDS)) {
            p.close()
            throw CopyFailed(safeName(p.name), "the app that shared it did not answer in time")
        }
        val safe = safeName(p.name)
        try {
            p.error?.let { throw it }
            if (p.size > copyLimit) throw TooBig(safe)
            val fd = p.pfd ?: throw IllegalStateException("the file was replaced")
            val dir = File(File(cacheDir, "gpx-import"), java.util.UUID.randomUUID().toString())
            dir.mkdirs()
            val out = File(dir, safe)
            try {
                ParcelFileDescriptor.AutoCloseInputStream(fd).use { i ->
                    out.outputStream().use { o ->
                        val buf = ByteArray(64 * 1024)
                        var total = 0L
                        while (true) {
                            val n = i.read(buf)
                            if (n < 0) break
                            total += n
                            // Whatever size was reported: stop at 1 GiB + 1.
                            if (total > copyLimit) throw TooBig(safe)
                            o.write(buf, 0, n)
                        }
                    }
                }
            } catch (e: Throwable) {
                dir.deleteRecursively()
                throw e
            }
            return out.path
        } catch (e: Exception) {
            throw CopyFailed(safe, e.message ?: e.javaClass.simpleName)
        } finally {
            p.close()
        }
    }

    private class CopyFailed(val fileName: String, message: String) : Exception(message)

    /**
     * Show over the lock screen and turn the screen on, only while the
     * alarm is up: the rest of the app is never usable over the lock screen.
     */
    @Suppress("DEPRECATION")
    private fun applyLockScreen() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
            setShowWhenLocked(overLockScreen)
            setTurnScreenOn(overLockScreen)
        } else {
            val flags = WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED or
                WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON
            if (overLockScreen) window.addFlags(flags) else window.clearFlags(flags)
        }
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        // Chart import (issue #81): lists a picked folder, opens files.
        chartImport = ChartImport(this, flutterEngine.dartExecutor.binaryMessenger)
        // Used by lib/gps/device_gps.dart: the plain GPS provider's fixes
        // at the interval Dart asks for (issue #152).
        val gps = GpsSource(this)
        gpsSource = gps
        EventChannel(flutterEngine.dartExecutor.binaryMessenger, GpsSource.CHANNEL)
            .setStreamHandler(gps)
        // Used by lib/gpx/gpx_actions.dart (OpenedGpx): "take" copies the
        // file opened with Dhruva to the cache and gives its path (null if
        // none). "opened" tells Dart a new file arrived while it runs.
        val openFile = MethodChannel(
            flutterEngine.dartExecutor.binaryMessenger,
            "org.dhruvanav.dhruva/open_file",
        )
        openFileChannel = openFile
        openFile.setMethodCallHandler { call, result ->
            if (call.method != "take") {
                result.notImplemented()
                return@setMethodCallHandler
            }
            val file = takePending()
            if (file == null) {
                result.success(null)
                return@setMethodCallHandler
            }
            Thread {
                var path: String? = null
                var failure: CopyFailed? = null
                try { path = copyToCache(file) } catch (e: CopyFailed) { failure = e } catch (e: Exception) { failure = CopyFailed("the file", e.message ?: "unreadable") }
                runOnUiThread {
                    if (path != null) result.success(path)
                    // Dart words it: "Could not open <name>: <message>".
                    else result.error("open_file", failure?.message, failure?.fileName)
                }
            }.start()
        }
        // Used by lib/downloads/download_service.dart: the chart download
        // service (a notification that keeps the process alive) and the
        // metered flag. Dart calls start only from a tap.
        val downloads = MethodChannel(
            flutterEngine.dartExecutor.binaryMessenger,
            "org.dhruvanav.dhruva/downloads",
        )
        val net = NetworkInfo(this)
        networkInfo = net
        ChartDownloadService.listener = { method, arg ->
            runOnUiThread { downloads.invokeMethod(method, arg) }
        }
        net.start { metered -> downloads.invokeMethod("meteredChanged", metered) }
        downloads.setMethodCallHandler { call, result ->
            try {
                when (call.method) {
                    "start" -> {
                        ChartDownloadService.start(this, call.argument<String>("title") ?: "Chart downloads")
                        result.success(null)
                    }
                    "update" -> {
                        ChartDownloadService.update(
                            call.argument<String>("title") ?: "Chart downloads",
                            call.argument<String>("text") ?: "",
                            call.argument<Int>("percent") ?: -1,
                        )
                        result.success(null)
                    }
                    "stop" -> {
                        ChartDownloadService.stop(this)
                        result.success(null)
                    }
                    // Back while a download runs: keep the process, hide the app.
                    "moveToBack" -> {
                        moveTaskToBack(true)
                        result.success(null)
                    }
                    "isMetered" -> result.success(net.isMetered())
                    else -> result.notImplemented()
                }
            } catch (e: Exception) {
                // For example Android refusing a service start.
                result.error("downloads", e.message, null)
            }
        }
        // Used by lib/anchor/alarm_service.dart: the anchor alarm plays on
        // the alarm stream at full volume, puts the volume back after Stop,
        // and shows over the lock screen only while it is up. Also the
        // MOB watch guard.
        MethodChannel(
            flutterEngine.dartExecutor.binaryMessenger,
            "org.dhruvanav.dhruva/alarm_volume",
        ).setMethodCallHandler { call, result ->
            val audio = applicationContext.getSystemService(Context.AUDIO_SERVICE) as AudioManager
            try {
                when (call.method) {
                    "raise" -> {
                        if (savedAlarmVolume == null) {
                            savedAlarmVolume = audio.getStreamVolume(AudioManager.STREAM_ALARM)
                        }
                        audio.setStreamVolume(
                            AudioManager.STREAM_ALARM,
                            audio.getStreamMaxVolume(AudioManager.STREAM_ALARM),
                            0,
                        )
                        result.success(null)
                    }
                    "restore" -> {
                        savedAlarmVolume?.let {
                            audio.setStreamVolume(AudioManager.STREAM_ALARM, it, 0)
                        }
                        savedAlarmVolume = null
                        result.success(null)
                    }
                    "showOverLockScreen" -> {
                        overLockScreen = call.arguments as? Boolean ?: false
                        applyLockScreen()
                        result.success(null)
                    }
                    // What is watched, for WatchGuard (issue #79).
                    "setWatchGuard" -> {
                        val kinds = (call.arguments as? List<*>)
                            ?.filterIsInstance<String>()?.toSet() ?: emptySet()
                        WatchGuard.write(applicationContext, kinds)
                        result.success(null)
                    }
                    else -> result.notImplemented()
                }
            } catch (e: Exception) {
                result.error("alarm_volume", e.message, null)
            }
        }
        // Test hooks for the plugin host (debuggable builds only).
        org.dhruvanav.dhruva.plugins.PluginTestChannel.register(flutterEngine, applicationContext)
    }
}
