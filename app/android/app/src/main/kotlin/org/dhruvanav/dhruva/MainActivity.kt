// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.content.Context
import android.content.Intent
import android.media.AudioManager
import android.os.Build
import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import android.view.WindowManager
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import java.io.File

class MainActivity : FlutterActivity() {
    companion object {
        /** Alarm stream volume before the anchor alarm raised it. */
        private var savedAlarmVolume: Int? = null

        /**
         * True only while the anchor alarm screen is up. Kept here so an
         * activity created by the alarm's full-screen intent applies it too.
         */
        private var overLockScreen = false
    }

    /** A GPX file another app opened with Dhruva, until Dart takes it. */
    private var openedUri: Uri? = null
    private var openFileChannel: MethodChannel? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        applyLockScreen()
        openedUri = viewedUri(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        viewedUri(intent)?.let {
            openedUri = it
            openFileChannel?.invokeMethod("opened", null)
        }
    }

    private fun viewedUri(intent: Intent?): Uri? =
        if (intent?.action == Intent.ACTION_VIEW) intent.data else null

    /**
     * Copy the opened file into cache/gpx-import (the engine reads paths,
     * not content URIs). Dart's cache folder is the same one.
     */
    private fun copyToCache(uri: Uri): String {
        var name: String? = null
        contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) name = it.getString(0)
        }
        val safe = (name ?: "").substringAfterLast('/').substringAfterLast('\\')
            .takeIf { it.isNotBlank() && it != "." && it != ".." } ?: "opened.gpx"
        val dir = File(cacheDir, "gpx-import").apply { mkdirs() }
        val out = File(dir, safe)
        val input = contentResolver.openInputStream(uri) ?: throw IllegalStateException("no stream")
        input.use { i -> out.outputStream().use { i.copyTo(it) } }
        return out.path
    }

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
            val uri = openedUri
            openedUri = null
            if (uri == null) {
                result.success(null)
                return@setMethodCallHandler
            }
            Thread {
                val path = try { copyToCache(uri) } catch (e: Exception) { null }
                runOnUiThread {
                    if (path != null) result.success(path)
                    else result.error("open_file", "Could not read the file", null)
                }
            }.start()
        }
        // Used by lib/anchor/alarm_service.dart: the anchor alarm plays on
        // the alarm stream at full volume, puts the volume back after Stop,
        // and shows over the lock screen only while it is up.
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
                    else -> result.notImplemented()
                }
            } catch (e: Exception) {
                result.error("alarm_volume", e.message, null)
            }
        }
    }
}
